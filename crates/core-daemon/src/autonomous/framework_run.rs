//! Core owns source authorization, phase ordering, attribution, evidence and cleanup.
use super::process;
use super::{
    boot_time::{BootDeadline, BootInstant},
    framework_fixture::FrameworkStore,
};
use std::os::unix::fs::MetadataExt;
use std::{
    fs,
    io::{self, Read},
    path::Path,
    time::Duration,
};
use vpnhide_diagnostic_model::{DiagnosticError, DiagnosticWorkerTask, framework::*};

const ACK_WAIT: Duration = Duration::from_millis(800);

pub(super) struct FrameworkRun {
    envelope: FrameworkEnvelope,
    phases: Vec<FrameworkPhaseEvidence>,
    last: Option<FrameworkWorkerRequest>,
    finished: bool,
    closed: bool,
    failure_context: &'static str,
    failure_io: Option<io::Error>,
    failure_logged: bool,
}
fn failed(_: impl std::fmt::Display) -> DiagnosticError {
    DiagnosticError::Disabled
}
fn boot_ms() -> io::Result<u64> {
    BootInstant::now()?.millis()
}
fn system_server(ack: &FrameworkAcknowledgement) -> bool {
    let root = Path::new("/proc");
    let dir = root.join(ack.system_server_pid.to_string());
    fs::metadata(&dir).is_ok_and(|m| m.uid() == 1000)
        && process::bounded_text(&dir.join("cmdline"), 512)
            .is_ok_and(|v| v.split('\0').next() == Some("system_server"))
        && process::process_identity(root, ack.system_server_pid)
            .is_ok_and(|p| p.start_ticks == ack.system_server_start_ticks)
}
impl FrameworkRun {
    #[cfg(target_os = "android")]
    pub fn recover_orphan(epoch: u64) -> Result<(), DiagnosticError> {
        let boot = process::bounded_text(Path::new(crate::native_boot::BOOT_ID_PATH), 128)
            .map_err(failed)?;
        FrameworkStore::production()
            .map_err(failed)?
            .reconcile_orphan(epoch, boot.trim(), boot_ms().map_err(failed)?)
            .map_err(failed)
    }
    pub fn new(
        task: &DiagnosticWorkerTask,
        worker: (u32, u32, u64),
        hash: String,
        deadline: BootDeadline,
    ) -> Result<Self, DiagnosticError> {
        if deadline.expired(BootInstant::now().map_err(failed)?) {
            return Err(DiagnosticError::Expired);
        }
        let mut entropy = [0u8; 32];
        fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut entropy))
            .map_err(failed)?;
        let nonce = entropy.iter().map(|b| format!("{b:02x}")).collect();
        let random_id =
            u32::from_le_bytes(entropy[..4].try_into().expect("four bytes")) & 0x3fff_ffff;
        let envelope = FrameworkEnvelope {
            version: FRAMEWORK_PROTOCOL,
            session: task.session,
            core_epoch: task.core_epoch,
            boot_id: process::bounded_text(Path::new(crate::native_boot::BOOT_ID_PATH), 128)
                .map_err(failed)?
                .trim()
                .into(),
            nonce,
            expected_hook_sha256: hash,
            worker_uid: worker.0,
            worker_pid: worker.1,
            worker_start_ticks: worker.2,
            expires_boot_ms: deadline.expires_millis().map_err(failed)?,
            generation: 0,
            phase: FrameworkPhase::Prepared,
            fixture: FrameworkFixtureSpec {
                vpn_net_id: 0x4000_0000 + (random_id & !1),
                ordinary_net_id: 0x4000_0001 + (random_id & !1),
                interface_name: task.interface_name(),
                mtu: task.mtu(),
                ordinary_interface_name: format!("ipsec{:010x}", task.session & 0xff_ffff_ffff),
                ordinary_mtu: 1519,
                vpn_transport_info: super::environment::sdk().is_none_or(|sdk| sdk >= 31),
                package_visibility: Some(
                    vpnhide_diagnostic_model::framework_packages::PACKAGE_VISIBILITY_TARGET.into(),
                ),
            },
        };
        if !envelope.valid() {
            return Err(DiagnosticError::Malformed);
        }
        if deadline.expired(BootInstant::now().map_err(failed)?) {
            return Err(DiagnosticError::Expired);
        }
        Ok(Self {
            envelope,
            phases: Vec::new(),
            last: None,
            finished: false,
            closed: false,
            failure_context: "worker request",
            failure_io: None,
            failure_logged: false,
        })
    }
    fn acknowledgement(
        &mut self,
        store: &FrameworkStore,
        validate: fn(&FrameworkAcknowledgement) -> bool,
        wait: Duration,
    ) -> Result<FrameworkAcknowledgement, DiagnosticError> {
        let until = BootDeadline::from_now(wait).map_err(failed)?;
        loop {
            self.failure_context = "framework deadline";
            if boot_ms().map_err(failed)? >= self.envelope.expires_boot_ms {
                return Err(DiagnosticError::Expired);
            }
            self.failure_context = "read fixture authority";
            if store.current().map_err(failed)?.as_ref() != Some(&self.envelope) {
                return Err(DiagnosticError::StaleSession);
            }
            self.failure_context = "read system_server acknowledgement";
            let ack = store
                .poll_acknowledgement(&self.envelope)
                .map_err(|error| {
                    self.failure_io = Some(error);
                    DiagnosticError::Disabled
                })?;
            if let Some(ack) = ack {
                self.failure_context = "verify system_server identity";
                if !validate(&ack) {
                    return Err(DiagnosticError::WrongProcess);
                }
                self.failure_context = "compare framework source identity";
                if self.phases.first().is_some_and(|first| {
                    first.acknowledgement.sources != ack.sources
                        || first.acknowledgement.system_server_pid != ack.system_server_pid
                        || first.acknowledgement.system_server_start_ticks
                            != ack.system_server_start_ticks
                }) {
                    return Err(DiagnosticError::StaleSession);
                }
                self.failure_context = "framework deadline";
                if boot_ms().map_err(failed)? >= self.envelope.expires_boot_ms {
                    return Err(DiagnosticError::Expired);
                }
                return Ok(ack);
            }
            self.failure_context = "timed out waiting for system_server acknowledgement";
            if until.expired(BootInstant::now().map_err(failed)?) {
                return Err(DiagnosticError::Disabled);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn step(
        &mut self,
        request: FrameworkWorkerRequest,
        debug: bool,
    ) -> Result<Option<FrameworkWorkerTask>, DiagnosticError> {
        let requested_phase = request.phase;
        self.failure_context = "open framework fixture store";
        self.failure_io = None;
        let started = if debug { boot_ms().ok() } else { None };
        let result = FrameworkStore::production()
            .map_err(failed)
            .and_then(|store| self.step_with(request, &store, system_server));
        if debug
            && !self.failure_logged
            && let Err(error) = &result
        {
            self.failure_logged = true;
            crate::alog::info(&format!(
                "diagnostics: framework session={} requested={requested_phase:?} phase={:?} samples={} failure={error:?} detail={} io={:?}",
                self.envelope.session,
                self.envelope.phase,
                self.phases.len(),
                self.failure_context,
                self.failure_io,
            ));
        }
        if let (Some(start), Ok(end)) = (started, boot_ms()) {
            crate::alog::info(&format!(
                "diagnostics timing session={} stage=framework_{requested_phase:?}_rpc boot_ms={end} duration_ms={} ok={}",
                self.envelope.session,
                end.saturating_sub(start),
                result.is_ok()
            ));
        }
        if debug && requested_phase == FrameworkWorkerPhase::Finished && result.is_ok() {
            self.log_unverified_framework();
        }
        result
    }

    fn log_unverified_framework(&self) {
        let proof = evaluate_framework(&self.phases, true).proven;
        for phase in &self.phases {
            if !proof.contains(&FrameworkCheck::Callbacks) {
                crate::alog::info(&format!(
                    "diagnostics: callback session={} phase={:?} sources={:?} observations={:?}",
                    self.envelope.session,
                    phase.envelope.phase,
                    phase.acknowledgement.callbacks,
                    phase.observation.callbacks,
                ));
            }
            if !proof.contains(&FrameworkCheck::PendingIntent) {
                crate::alog::info(&format!(
                    "diagnostics: PendingIntent session={} phase={:?} sources={:?} observations={:?}",
                    self.envelope.session,
                    phase.envelope.phase,
                    phase.acknowledgement.pending_intents,
                    phase.observation.pending_intents,
                ));
            }
            if self.envelope.fixture.package_visibility.is_some()
                && !proof.contains(&FrameworkCheck::PackageVisibility)
            {
                crate::alog::info(&format!(
                    "diagnostics: package visibility session={} phase={:?} sources={:?} observations={:?}",
                    self.envelope.session,
                    phase.envelope.phase,
                    phase.acknowledgement.package_visibility,
                    phase.observation.package_visibility,
                ));
            }
        }
    }
    fn step_with(
        &mut self,
        request: FrameworkWorkerRequest,
        store: &FrameworkStore,
        validate: fn(&FrameworkAcknowledgement) -> bool,
    ) -> Result<Option<FrameworkWorkerTask>, DiagnosticError> {
        self.failure_context = "validate worker request";
        if self.closed {
            return if self.finished && self.last.as_ref() == Some(&request) {
                Ok(None)
            } else {
                Err(DiagnosticError::Expired)
            };
        }
        if boot_ms().map_err(failed)? >= self.envelope.expires_boot_ms {
            return Err(DiagnosticError::Expired);
        }
        if request.session != self.envelope.session
            || request.core_epoch != self.envelope.core_epoch
            || request.hook_sha256 != self.envelope.expected_hook_sha256
        {
            return Err(DiagnosticError::StaleSession);
        }
        if request.previous.as_ref().is_some_and(|v| !v.bounded()) {
            return Err(DiagnosticError::Malformed);
        }
        let first = self.last.is_none();
        if self.last.as_ref() != Some(&request) {
            if self.finished {
                return Err(DiagnosticError::StaleSession);
            }
            self.advance(store, &request, validate)?;
            self.last = Some(request.clone());
        }
        if self.finished {
            return Ok(None);
        }
        // The first reply also constructs the detached Android network objects.
        // A current-boot report lets initialization use up to a quarter of
        // the four-phase lease. It cannot authorize a reply or extend the lease.
        let wait = if first && store.hook_reported(&self.envelope.boot_id) {
            Duration::from_millis(FRAMEWORK_LEASE_MS / 4)
        } else {
            ACK_WAIT
        };
        let ack = self.acknowledgement(store, validate, wait)?;
        Ok(Some(FrameworkWorkerTask {
            phase: request.phase,
            vpn_handle: ack.sources.vpn_handle,
            ordinary_handle: ack.sources.ordinary_handle,
            vpn_marker: self.envelope.fixture.interface_name.clone(),
            ordinary_marker: self.envelope.fixture.ordinary_interface_name.clone(),
            package_visibility: self.envelope.fixture.package_visibility.clone(),
        }))
    }
    fn advance(
        &mut self,
        store: &FrameworkStore,
        request: &FrameworkWorkerRequest,
        validate: fn(&FrameworkAcknowledgement) -> bool,
    ) -> Result<(), DiagnosticError> {
        let ordinal = match request.phase {
            FrameworkWorkerPhase::Prepared => 0,
            FrameworkWorkerPhase::Raw => 1,
            FrameworkWorkerPhase::Protected => 2,
            FrameworkWorkerPhase::Revoked => 3,
            FrameworkWorkerPhase::Finished => 4,
        };
        if ordinal == 0 {
            if self.last.is_some() || request.previous.is_some() {
                return Err(DiagnosticError::StaleSession);
            }
            self.failure_context = "reconcile previous framework fixture";
            store
                .reconcile_orphan(
                    self.envelope.core_epoch,
                    &self.envelope.boot_id,
                    boot_ms().map_err(failed)?,
                )
                .map_err(failed)?;
            self.failure_context = "publish initial framework fixture";
            store.publish(None, &self.envelope).map_err(failed)?;
        } else {
            if self.last.is_none() || ordinal != self.envelope.generation + 1 {
                return Err(DiagnosticError::StaleSession);
            }
            let observation = request.previous.clone().ok_or(DiagnosticError::Malformed)?;
            let acknowledgement = self.acknowledgement(store, validate, ACK_WAIT)?;
            let evidence = FrameworkPhaseEvidence {
                envelope: self.envelope.clone(),
                acknowledgement,
                observation,
            };
            if let Some(phase) = request.phase.authority_phase() {
                let next = self.envelope.for_phase(phase);
                self.failure_context = "publish next framework phase";
                store.publish(Some(&self.envelope), &next).map_err(failed)?;
                self.envelope = next;
            } else {
                self.failure_context = "revoke framework fixture";
                store.revoke(&self.envelope).map_err(failed)?;
                self.finished = true;
            }
            self.phases.push(evidence);
        }
        Ok(())
    }
    pub fn cleanup(&mut self) -> (ScopedFrameworkResult, bool) {
        // A step admitted before cancellation may acquire this mutex afterward.
        // Terminalize before I/O so it can never republish a cleaned authorization.
        self.closed = true;
        let cleaned = FrameworkStore::production()
            .and_then(|store| self.cleanup_store(&store))
            .unwrap_or(false);
        (evaluate_framework(&self.phases, cleaned), cleaned)
    }
    fn cleanup_store(&mut self, store: &FrameworkStore) -> io::Result<bool> {
        self.closed = true;
        match store.current()? {
            None => Ok(true),
            Some(current)
                if current.session == self.envelope.session
                    && current.core_epoch == self.envelope.core_epoch
                    && current.nonce == self.envelope.nonce =>
            {
                store.revoke(&current)?;
                Ok(true)
            }
            Some(_) => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Instant;
    fn run() -> FrameworkRun {
        let mut envelope: FrameworkEnvelope = serde_json::from_str(include_str!(
            "../../../../fixtures/diagnostics/framework-envelope.json"
        ))
        .unwrap();
        envelope.expires_boot_ms = boot_ms().unwrap() + 20_000;
        FrameworkRun {
            envelope,
            phases: vec![],
            last: None,
            finished: false,
            closed: false,
            failure_context: "worker request",
            failure_io: None,
            failure_logged: false,
        }
    }
    fn request(run: &FrameworkRun, phase: FrameworkWorkerPhase) -> FrameworkWorkerRequest {
        FrameworkWorkerRequest {
            session: run.envelope.session,
            core_epoch: run.envelope.core_epoch,
            hook_sha256: run.envelope.expected_hook_sha256.clone(),
            phase,
            previous: (phase != FrameworkWorkerPhase::Prepared)
                .then(FrameworkObservation::unavailable),
        }
    }
    fn ack(envelope: &FrameworkEnvelope) -> FrameworkAcknowledgement {
        FrameworkAcknowledgement {
            version: vpnhide_diagnostic_model::framework::FRAMEWORK_PROTOCOL,
            session: envelope.session,
            core_epoch: envelope.core_epoch,
            nonce: envelope.nonce.clone(),
            generation: envelope.generation,
            phase: envelope.phase,
            worker_uid: envelope.worker_uid,
            worker_pid: envelope.worker_pid,
            worker_start_ticks: envelope.worker_start_ticks,
            sources: FrameworkSourceIdentity {
                vpn_handle: 151,
                ordinary_handle: 152,
                profile_sha256: "d".repeat(64),
            },
            fixture: envelope.fixture.clone(),
            system_server_pid: 44,
            system_server_start_ticks: 55,
            hook_sha256: envelope.expected_hook_sha256.clone(),
            networks_source: false,
            network_for_type_source: false,
            capabilities_source: false,
            properties_source: false,
            networks_filtered: false,
            capabilities_filtered: false,
            properties_filtered: false,
            active_network: Default::default(),
            callbacks: vec![],
            pending_intents: vec![],
            package_visibility: vec![],
            legacy: Default::default(),
        }
    }
    #[test]
    fn framework_inherits_run_deadline_and_expired_phase_cannot_publish() {
        use vpnhide_diagnostic_model::{InterfaceId, NativeFixtureSpec, OrdinaryControl};
        let template = run().envelope;
        let task = DiagnosticWorkerTask {
            native_collector: vpnhide_diagnostic_model::NativeCollector::AndroidWorker,
            read_twin: false,
            framework: true,
            routes: None,
            session: template.session,
            core_epoch: template.core_epoch,
            fixture: Some(NativeFixtureSpec {
                session: template.session,
                interface: InterfaceId {
                    name: template.fixture.interface_name,
                    index: 42,
                },
                flags: 16,
                mtu: template.fixture.mtu,
                ordinary: OrdinaryControl {
                    interface: InterfaceId {
                        name: "lo".into(),
                        index: 1,
                    },
                    flags: 73,
                    mtu: 65536,
                },
            }),
        };
        let deadline = BootDeadline::from_now(Duration::from_secs(5)).unwrap();
        let mut run = FrameworkRun::new(&task, (10123, 456, 30), "a".repeat(64), deadline).unwrap();
        assert_eq!(
            run.envelope.fixture.package_visibility.as_deref(),
            Some(vpnhide_diagnostic_model::framework_packages::PACKAGE_VISIBILITY_TARGET)
        );
        assert_eq!(
            run.envelope.expires_boot_ms,
            deadline.expires_millis().unwrap()
        );
        let expired = BootInstant::at(0).after(Duration::ZERO).unwrap();
        assert!(matches!(
            FrameworkRun::new(&task, (10123, 456, 30), "a".repeat(64), expired),
            Err(DiagnosticError::Expired)
        ));
        run.envelope.expires_boot_ms = boot_ms().unwrap().saturating_sub(1);
        let directory = tempfile::tempdir().unwrap();
        let owner = unsafe { libc::geteuid() };
        let store = FrameworkStore::open(directory.path(), owner, owner).unwrap();
        assert_eq!(
            run.step_with(
                request(&run, FrameworkWorkerPhase::Prepared),
                &store,
                |_| panic!("expired run cannot reach ACK authentication")
            ),
            Err(DiagnosticError::Expired)
        );
        assert_eq!(store.current().unwrap(), None);
        assert!(run.phases.is_empty());
    }
    #[test]
    fn real_channel_phase_order_lost_reply_retry_and_cleanup_are_bounded_and_exact() {
        let directory = tempfile::tempdir().unwrap();
        let owner = unsafe { libc::geteuid() };
        let store = Arc::new(FrameworkStore::open(directory.path(), owner, owner).unwrap());
        let mut run = run();
        let status = directory.path().join("vpnhide_lsposed_state");
        assert!(!store.hook_reported(&run.envelope.boot_id));
        fs::write(&status, "meta boot_id previous\n").unwrap();
        assert!(!store.hook_reported(&run.envelope.boot_id));
        fs::write(&status, format!("meta boot_id {}\n", run.envelope.boot_id)).unwrap();
        assert!(store.hook_reported(&run.envelope.boot_id));
        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let store = store.clone();
            let stop = stop.clone();
            let path = directory.path().to_owned();
            std::thread::spawn(move || {
                let end = Instant::now() + Duration::from_secs(5);
                let mut old = None;
                while !stop.load(Ordering::Relaxed) && Instant::now() < end {
                    if let Ok(Some(envelope)) = store.current()
                        && old.as_ref() != Some(&envelope)
                    {
                        use std::io::Write;
                        if old.is_none() {
                            // Cold initialization in system_server can exceed the
                            // ordinary poll limit even with a healthy channel.
                            std::thread::sleep(Duration::from_millis(1100));
                        }
                        let mut file = tempfile::NamedTempFile::new_in(&path).unwrap();
                        file.write_all(&serde_json::to_vec(&ack(&envelope)).unwrap())
                            .unwrap();
                        file.persist(path.join(super::super::framework_fixture::ACK_FILE))
                            .unwrap();
                        old = Some(envelope);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        };
        let expiry = run.envelope.expires_boot_ms;
        assert_eq!(
            run.step_with(request(&run, FrameworkWorkerPhase::Raw), &store, |_| true),
            Err(DiagnosticError::StaleSession)
        );
        for phase in [
            FrameworkWorkerPhase::Prepared,
            FrameworkWorkerPhase::Raw,
            FrameworkWorkerPhase::Protected,
            FrameworkWorkerPhase::Revoked,
            FrameworkWorkerPhase::Finished,
        ] {
            let mut request = request(&run, phase);
            if phase == FrameworkWorkerPhase::Revoked {
                // The worker submits its Protected list while requesting Revoked.
                use vpnhide_diagnostic_model::Sample;
                for invalid in [vec![0, 152], (1..=257).collect()] {
                    request.previous.as_mut().unwrap().networks = Sample::Value(invalid);
                    assert_eq!(
                        run.step_with(request.clone(), &store, |_| true),
                        Err(DiagnosticError::Malformed)
                    );
                }
                request.previous.as_mut().unwrap().networks = Sample::Value(vec![11, 152, 11]);
            }
            let result = run.step_with(request.clone(), &store, |_| true).unwrap();
            assert_eq!(run.step_with(request, &store, |_| true).unwrap(), result);
            assert_eq!(run.envelope.expires_boot_ms, expiry);
        }
        stop.store(true, Ordering::Relaxed);
        writer.join().unwrap();
        assert_eq!(run.phases.len(), 4);
        assert!(store.current().unwrap().is_none());
        assert!(!evaluate_framework(&run.phases, true).failures.is_empty());
        assert_eq!(
            run.step_with(request(&run, FrameworkWorkerPhase::Raw), &store, |_| true),
            Err(DiagnosticError::StaleSession)
        );
    }
    #[test]
    fn admitted_step_after_cleanup_cannot_republish_even_an_initial_prepared_phase() {
        let directory = tempfile::tempdir().unwrap();
        let owner = unsafe { libc::geteuid() };
        let store = FrameworkStore::open(directory.path(), owner, owner).unwrap();
        let mut run = run();
        let admitted = request(&run, FrameworkWorkerPhase::Prepared);
        assert!(run.cleanup_store(&store).unwrap());
        assert_eq!(
            run.step_with(admitted, &store, |_| true),
            Err(DiagnosticError::Expired)
        );
        assert!(store.current().unwrap().is_none());
    }
    #[test]
    fn known_cleanup_retries_after_ack_failure_without_reopening_authorization() {
        let directory = tempfile::tempdir().unwrap();
        let owner = unsafe { libc::geteuid() };
        let store = FrameworkStore::open(directory.path(), owner, owner).unwrap();
        let mut run = run();
        store.publish(None, &run.envelope).unwrap();
        fs::write(
            directory
                .path()
                .join(super::super::framework_fixture::ACK_FILE),
            b"malformed",
        )
        .unwrap();
        assert!(run.cleanup_store(&store).is_err());
        assert!(store.current().unwrap().is_none());
        assert!(run.cleanup_store(&store).unwrap());
        assert_eq!(
            run.step_with(
                request(&run, FrameworkWorkerPhase::Prepared),
                &store,
                |_| true
            ),
            Err(DiagnosticError::Expired)
        );
    }
    #[test]
    fn changed_code_epoch_observation_and_phase_do_not_relabel_evidence() {
        let directory = tempfile::tempdir().unwrap();
        let owner = unsafe { libc::geteuid() };
        let store = FrameworkStore::open(directory.path(), owner, owner).unwrap();
        let mut run = run();
        let mut bad = request(&run, FrameworkWorkerPhase::Prepared);
        bad.core_epoch += 1;
        assert_eq!(
            run.step_with(bad, &store, |_| true),
            Err(DiagnosticError::StaleSession)
        );
        let mut bad = request(&run, FrameworkWorkerPhase::Prepared);
        bad.hook_sha256 = "e".repeat(64);
        assert_eq!(
            run.step_with(bad, &store, |_| true),
            Err(DiagnosticError::StaleSession)
        );
        let mut bad = request(&run, FrameworkWorkerPhase::Prepared);
        bad.previous = Some(FrameworkObservation::unavailable());
        assert_eq!(
            run.step_with(bad, &store, |_| true),
            Err(DiagnosticError::StaleSession)
        );
        assert!(store.current().unwrap().is_none());
    }
}
