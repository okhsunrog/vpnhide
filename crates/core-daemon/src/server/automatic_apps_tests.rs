//! Exercise the real writer and package observation. Only child processes
//! receive the temporary PackageManager and firewall executables.
use super::*;
use crate::{config_file, ports, runtime::RuntimeWatch};
use std::fs;
use std::path::Path;
use vpnhide_core_rpc::{
    ApplyError, ApplyState,
    AutomaticRole::{self, *},
    ConfigAppField, ExistingApps, NativeBackend, SaveError, SaveRequest, SaveResult,
};

const STATUS: &str = "vpnhide 1 status\nbackend 0x4\nkver 0x60100\nhooks 0x20003ff\nerror 0x0\n";
const OWNER: &str = "package:android uid:1000\n";

fn unbound(root: &Path, epoch: u64) -> Arc<CoreState> {
    ports::tests::stub_package_manager(root);
    ports::tests::dual_ok_stubs(root);
    let config = root.join("config.json");
    if !config.exists() {
        config_file::write_atomic(&config, &Default::default()).unwrap();
    }
    CoreState::load_with_journal(
        Publisher::new(epoch, Default::default()),
        config,
        Some(root.join("journal")),
        Some(root.join("ctl")),
    )
    .unwrap()
}

fn start(root: &Path, epoch: u64) -> Arc<CoreState> {
    let ctl = root.join("ctl");
    fs::write(&ctl, STATUS).unwrap();
    let state = unbound(root, epoch);
    let env = crate::native_boot::NativeEnv::from_env(Some(ctl.clone())).unwrap();
    state.start_native_boot(env, epoch);
    let observation = crate::backend::detect(&ctl, root);
    assert_eq!(observation.current(), Some(NativeBackend::Builtin));
    state
        .publisher
        .update(|s| s.runtime.native.observation = observation);
    assert_eq!(
        state.snapshot().runtime.native.selected(),
        Some(NativeBackend::Builtin)
    );
    state
}

fn save(state: &CoreState, edit: ConfigEdit) -> Result<SaveResult, SaveError> {
    state.save(SaveRequest {
        epoch: state.publisher.epoch(),
        base: BaseRef {
            revision: state.config_revision(),
        },
        edit,
    })
}

fn roles(requested: &[AutomaticRole], existing: ExistingApps) -> ConfigEdit {
    ConfigEdit::Batch {
        edits: vec![ConfigEdit::RussianApps {
            roles: requested.iter().copied().collect(),
            existing,
        }],
    }
}

fn observe(state: &CoreState, watch: &mut RuntimeWatch, root: &Path) -> Result<(), SaveError> {
    let before = state.watch_input().unwrap();
    let mut next = watch.clone();
    let changes = next.sample_at(&before, &root.join("packages.list"));
    state.reconcile_observation(before, changes)?;
    *watch = next;
    Ok(())
}

#[test]
fn keep_existing_and_background_install_share_one_scan_with_native_and_ports() {
    let Some(root) = ports::isolated_fixture(false) else {
        return;
    };
    let state = start(&root, 11);
    let saved = || {
        config_file::read(&root.join("config.json"))
            .unwrap()
            .unwrap()
    };
    let dump = root.join("uids");
    let ctl = root.join("ctl");
    let signal = root.join("packages.list");
    let keep = roles(&[Java, Native, Ports, AppHiding], ExistingApps::Keep);
    let before = saved();
    assert!(matches!(
        save(&state, keep.clone()),
        Err(SaveError::Refused(SubmitError::Rejected { .. }))
    ));
    assert_eq!(saved(), before);
    fs::write(&signal, "first").unwrap();
    let old = format!("{OWNER}package:ru.old uid:10234\n");
    fs::write(&dump, &old).unwrap();
    save(&state, keep).unwrap();
    assert!(saved().apps.is_empty());
    assert_eq!(saved().settings.russian_apps.excluded["ru.old"].len(), 4);
    let mut watch = RuntimeWatch::default();
    observe(&state, &mut watch, &root).unwrap();
    fs::write(&ctl, STATUS).unwrap();
    fs::write(root.join("reads"), "").unwrap();
    fs::write(
        &dump,
        format!("{old}package:ru.fresh uid:10456\npackage:com.global uid:10500\n"),
    )
    .unwrap();
    fs::rename(&dump, &signal).unwrap();
    assert!(observe(&state, &mut watch, &root).is_err());
    assert!(saved().apps.is_empty());
    fs::copy(&signal, &dump).unwrap();
    fs::write(root.join("reads"), "").unwrap();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(fs::read_to_string(root.join("reads")).unwrap(), "read\n");
    let confirmed = saved();
    let app = &confirmed.apps["ru.fresh"];
    assert_eq!(confirmed.apps.len(), 1);
    assert!(app.java && app.native.enabled && app.ports && app.app_hiding && !app.hidden);
    let native = vpnhide_protocol::parse_config(&fs::read(&ctl).unwrap()).unwrap();
    assert_eq!(native.targets.len(), 1);
    assert_eq!(native.targets[0].uid, 10456);
    let live = state.snapshot();
    assert_eq!(live.config.as_ref(), Some(&confirmed));
    assert!(matches!(live.runtime.ports.ipv4, ApplyState::Applied(_)));
    assert!(matches!(live.runtime.ports.ipv6, ApplyState::Applied(_)));
    assert!(live.operations.is_empty());
    state.shutdown();
}

#[test]
fn java_only_replays_a_missed_install_after_restart_and_keeps_a_manual_exception() {
    let Some(root) = ports::isolated_fixture(false) else {
        return;
    };
    let state = start(&root, 1);
    let dump = root.join("uids");
    fs::write(
        &dump,
        format!("{OWNER}package:com.yandex.existing uid:10123\n"),
    )
    .unwrap();
    save(&state, roles(&[Java], ExistingApps::Include)).unwrap();
    let pkg = "com.yandex.existing";
    assert!(state.snapshot().config.unwrap().apps[pkg].java);
    save(
        &state,
        ConfigEdit::App {
            pkg: pkg.into(),
            field: ConfigAppField::Java,
            value: Default::default(),
        },
    )
    .unwrap();
    state.shutdown();
    drop(state);
    fs::remove_file(&dump).unwrap();
    let state = start(&root, 2);
    let mut watch = RuntimeWatch::default();
    assert!(observe(&state, &mut watch, &root).is_err());
    fs::write(
        &dump,
        format!("{OWNER}package:{pkg} uid:10677\npackage:ru.offline uid:10700\n"),
    )
    .unwrap();
    observe(&state, &mut watch, &root).unwrap();
    let config = state.snapshot().config.unwrap();
    assert!(config.apps["ru.offline"].java);
    assert!(!config.apps.contains_key(pkg));
    assert!(config.settings.russian_apps.excluded[pkg].contains(&Java));
    let revision = state.config_revision();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(revision, state.config_revision());
    fs::remove_file(&dump).unwrap();
    save(&state, roles(&[], ExistingApps::Keep)).unwrap();
    assert!(state.snapshot().config.unwrap().apps["ru.offline"].java);
    state.shutdown();
}

#[tokio::test]
async fn boot_delivery_superseding_a_package_scan_does_not_cost_an_observer_interval() {
    use std::time::Duration;
    use tokio::time::{sleep, timeout};
    use vpnhide_core_rpc::{PortsPolicyId, PortsRuntime};

    let Some(root) = ports::isolated_fixture(false) else {
        return;
    };
    let state = unbound(&root, 51);
    fs::write(root.join("uids"), OWNER).unwrap();
    save(&state, roles(&[Java], ExistingApps::Include)).unwrap();
    fs::remove_file(root.join("reads")).unwrap();
    fs::write(
        root.join("uids"),
        format!("{OWNER}package:ru.early uid:10700\n"),
    )
    .unwrap();
    let pause = root.join("pause-inventory");
    fs::write(&pause, "").unwrap();

    let mut updates = state.publisher.subscribe();
    let task = tokio::spawn(crate::observer::supervise(state.clone()));
    timeout(Duration::from_secs(5), async {
        while !root.join("reads").exists() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("observer started its first package read");
    // The boot writer finishes Ports during the scan. There's no further
    // package event or receiver change to wake a discarded sample.
    state.publisher.update(|s| {
        s.runtime.ports = PortsRuntime::both(ApplyState::Applied(PortsPolicyId {
            rules: [1; 32],
            netd: None,
        }));
    });
    fs::remove_file(pause).unwrap();
    let ready = timeout(
        Duration::from_secs(5),
        updates.wait_for(|p| {
            p.snapshot
                .config
                .as_ref()
                .is_some_and(|c| c.apps.contains_key("ru.early"))
        }),
    )
    .await;
    task.abort();
    let _ = ready
        .expect("a superseded sample should be retried after settlement")
        .unwrap();
    assert_eq!(fs::read(root.join("reads")).unwrap(), b"read\nread\n");
    state.shutdown();
}

#[test]
fn automatic_selection_rejects_an_impossible_group_before_a_backend_is_selected() {
    let Some(root) = ports::isolated_fixture(false) else {
        return;
    };
    let state = unbound(&root, 55);
    let dump = root.join("uids");
    let mut packages = OWNER.to_owned();
    let limit = NativeBackend::Builtin.limits().target_uids;
    for i in 0..limit {
        packages.push_str(&format!("package:ru.bulk{i} uid:{}\n", 10010 + i));
    }
    let too_many = format!("{packages}package:ru.one.more uid:10999\n");
    let include = roles(&[Java, Native], ExistingApps::Include);
    fs::write(&dump, &too_many).unwrap();
    assert!(matches!(
        save(&state, include.clone()),
        Err(SaveError::Refused(SubmitError::NativeCapacityExceeded(report)))
            if report.total == report.capacity + 1
    ));
    assert_eq!(state.config_revision(), 1);
    fs::write(&dump, &packages).unwrap();
    save(&state, include).unwrap();
    let revision = state.config_revision();
    assert_eq!(state.snapshot().config.unwrap().apps.len(), limit);
    assert_eq!(state.snapshot().runtime.native.selected(), None);

    fs::write(&dump, too_many).unwrap();
    let mut watch = RuntimeWatch::default();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(state.config_revision(), revision);
    let cfg = state.snapshot().config.unwrap();
    assert!(!cfg.apps.contains_key("ru.one.more"));
    assert_eq!(cfg.apps.len(), limit);
    assert!(!root.join("ctl").exists());
    // Users can still turn Native off for new matches.
    save(&state, roles(&[Java], ExistingApps::Keep)).unwrap();
    observe(&state, &mut watch, &root).unwrap();
    let app = &state.snapshot().config.unwrap().apps["ru.one.more"];
    assert!(app.java && !app.native.enabled);
    state.shutdown();
}

#[test]
fn overflow_refuses_explicit_and_unattended_additions_without_overwriting_policy() {
    let Some(root) = ports::isolated_fixture(false) else {
        return;
    };
    let state = start(&root, 44);
    let dump = root.join("uids");
    let mut packages = OWNER.to_owned();
    for index in 0..=NativeBackend::Builtin.limits().target_uids {
        packages.push_str(&format!("package:ru.app{index} uid:{}\n", 10010 + index));
    }
    fs::write(&dump, &packages).unwrap();
    assert!(matches!(
        save(&state, roles(&[Native], ExistingApps::Include)),
        Err(SaveError::Refused(SubmitError::NativeCapacityExceeded(_)))
    ));
    assert_eq!(state.config_revision(), 1);
    fs::write(&dump, format!("{OWNER}package:ru.app0 uid:10999\n")).unwrap();
    save(&state, roles(&[Native], ExistingApps::Include)).unwrap();
    let revision = state.config_revision();
    let targets = || {
        vpnhide_protocol::parse_config(&fs::read(root.join("ctl")).unwrap())
            .unwrap()
            .targets
    };
    assert_eq!(targets()[0].uid, 10999);
    fs::write(root.join("ctl"), STATUS).unwrap();
    fs::write(root.join("packages.list"), "expanded").unwrap();
    fs::write(&dump, packages).unwrap();
    let mut watch = RuntimeWatch::default();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(state.snapshot().config.unwrap().apps.len(), 1);
    assert_eq!(state.config_revision(), revision);
    assert_eq!(targets().len(), 1);
    assert_eq!(targets()[0].uid, 10010);
    assert_eq!(
        state.snapshot().runtime.native.policy(),
        ApplyState::Failed(ApplyError::NativeCapacityExceeded)
    );
    let status = state.snapshot().native_view();
    assert_eq!(
        status.setup,
        vpnhide_core_rpc::NativeSetupHealth::DeliveryFailed
    );
    assert!(matches!(
        status.delivery.and_then(|d| d.detail),
        Some(vpnhide_core_rpc::NativeDeliveryDetail::Capacity(report)) if report.total == report.capacity + 1
    ));
    let reads = fs::read(root.join("reads")).unwrap();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(fs::read(root.join("reads")).unwrap(), reads);
    fs::write(root.join("ctl"), STATUS).unwrap();
    fs::write(
        &dump,
        format!("{OWNER}package:ru.app0 uid:10010\npackage:ru.app1 uid:10011\n"),
    )
    .unwrap();
    fs::write(root.join("new"), "smaller").unwrap();
    fs::rename(root.join("new"), root.join("packages.list")).unwrap();
    observe(&state, &mut watch, &root).unwrap();
    assert_eq!(targets().len(), 2);
    assert_eq!(state.snapshot().config.unwrap().apps.len(), 2);
    assert_eq!(
        state.snapshot().runtime.native.applied(),
        Some(NativeBackend::Builtin)
    );
    state.shutdown();
}
