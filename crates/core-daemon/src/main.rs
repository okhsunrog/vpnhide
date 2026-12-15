//! Runnable core:
//!   - `vpnhide-core service` — the module's boot entry: production profile from compiled-in
//!     paths, detach, then serve as below (with boot apply).
//!   - (default) `vpnhide-core [socket]` — bind, serve, observation loop; with
//!     `VPNHIDE_BOOT_APPLY=1` re-applies Native/Ports once after load (module boot).
//!   - `vpnhide-core boot-apply` — load, fence/reconcile, re-apply, write boot_status, exit.
//!   - `vpnhide-core dump [socket]` — connect as a client and print the current snapshot.
//!   - `vpnhide-core maintenance-reset allocate|submit|query ...` — narrow typed reset client.
//!   - `vpnhide-core project [config.json]` — print control-v2 wire (**read-only**).
//!   - `vpnhide-core status [ctl]` — print telemetry-v1 status (**read-only**).
//!   - `vpnhide-core probe …|observe …` — one-shot root probes core runs as its own child.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use vpnhide_core_client::CoreClient;
use vpnhide_core_daemon::config_file::{self, config_path_from_env};
use vpnhide_core_daemon::journal::journal_path_from_env;
use vpnhide_core_daemon::{CoreState, Publisher};
use vpnhide_core_daemon::{activation, backend};
use vpnhide_core_rpc::StateSnapshot;

const DEFAULT_SOCKET: &str = "/data/local/tmp/vpnhide-core.sock";
const DEFAULT_CTL: &str = "/proc/vpnhide_ctl";

fn main() {
    let all: Vec<String> = std::env::args().skip(1).collect();
    use vpnhide_core_daemon::autonomous::kernel_worker;
    let worker: Option<fn() -> std::io::Result<()>> = match all.as_slice() {
        [mode] if mode == kernel_worker::MODE => Some(kernel_worker::worker),
        [mode] if mode == kernel_worker::TWIN_MODE => Some(kernel_worker::twin_worker),
        _ => None,
    };
    if let Some(worker) = worker {
        if let Err(error) = worker() {
            eprintln!("kernel diagnostic worker: {error}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(code) = vpnhide_core_daemon::probe_cli::run(&all) {
        std::process::exit(code);
    }
    if all.first().map(String::as_str) == Some("install-handoff") {
        let result = match all.as_slice() {
            [_, path] => {
                let path = Path::new(path);
                vpnhide_core_daemon::maintenance::zygisk_projection::install::run(path).map(|()| {
                    vpnhide_core_daemon::service::record_manager_install(path);
                })
            }
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "install-handoff requires the manager Core stage",
            )),
        };
        if let Err(error) = result {
            eprintln!("Core installation refused: {error}");
            std::process::exit(1);
        }
        return;
    }
    if all.first().map(String::as_str) == Some("service") {
        // The module's boot entry (`service.sh` is one `exec` of this): production
        // profile, persist dir, detach, then serve. Before any thread exists.
        vpnhide_core_daemon::service::enter();
        let code = vpnhide_core_daemon::service::supervise();
        vpnhide_core_daemon::service::exited(code);
        std::process::exit(code);
    }
    if all.first().map(String::as_str) == Some("service-worker") {
        let exe = std::env::current_exe().expect("worker executable");
        // SAFETY: main has not started the runtime or any threads.
        unsafe {
            vpnhide_core_daemon::service::configure_production_environment(
                &vpnhide_core_daemon::service::modules_root(&exe),
            )
        };
    }
    daemon_main();
}

#[tokio::main]
async fn daemon_main() {
    let mut args = std::env::args().skip(1);
    let first = args.next().unwrap_or_default();
    match first.as_str() {
        "maintenance-reset" => {
            match vpnhide_core_daemon::reset_cli::run(&args.collect::<Vec<_>>()).await {
                Ok(reply) => println!(
                    "{}",
                    serde_json::to_string(&reply).expect("reset reply serialization")
                ),
                Err(error) => {
                    eprintln!("{error}");
                    std::process::exit(2);
                }
            }
            return;
        }
        "dump" => {
            dump(&args.next().unwrap_or_else(|| DEFAULT_SOCKET.to_owned())).await;
            return;
        }
        "project" => {
            project(args.next());
            return;
        }
        "status" => {
            status(&args.next().unwrap_or_else(|| DEFAULT_CTL.to_owned()));
            return;
        }
        "boot-apply" => {
            boot_apply_once();
            return;
        }
        _ => {}
    }
    let path = if first.is_empty() || first == "service-worker" {
        DEFAULT_SOCKET.to_owned()
    } else {
        first
    };
    run(&path).await;
}

/// Read-only: detect the active native backend, project a config file to *its* control-v2
/// wire, and print it — the centralized flow (detect → project for the detected family).
fn project(config_arg: Option<String>) {
    let path = config_arg
        .map(std::path::PathBuf::from)
        .unwrap_or_else(config_path_from_env);
    let config = match config_file::read(&path) {
        Ok(Some(config)) => config,
        Ok(None) => {
            eprintln!("project: no usable config at {}", path.display());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("project: read failed on {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    let ctl = activation::kmod_ctl_path_from_env().unwrap_or_else(|| DEFAULT_CTL.into());
    let modules = backend::kernel_modules_from_env();
    let kpm_lock = backend::kpm_lock_from_env();
    let observed = backend::detect_managed(
        &ctl,
        modules
            .as_deref()
            .unwrap_or_else(|| Path::new(backend::MODULES_ROOT)),
        kpm_lock.as_deref(),
    );
    let Some(runtime) = observed.status.status() else {
        eprintln!(
            "project: no compatible active native backend (kernel node: {})",
            ctl.display()
        );
        std::process::exit(1);
    };
    match activation::project_native_wire(&config, runtime.backend) {
        Ok(wire) => print!("{wire}"),
        Err(e) => {
            eprintln!("project: {e}");
            std::process::exit(1);
        }
    }
}

/// Read-only: read a kernel control node's telemetry-v1 status and print it, plus the
/// detected native-backend identity (active + installed).
fn status(ctl: &str) {
    match activation::read_status(Path::new(ctl)) {
        Ok(s) => println!(
            "backend=0x{:x} kver=0x{:x} hooks=0x{:x} error=0x{:x}",
            s.backend, s.kver, s.hooks, s.error,
        ),
        Err(e) => {
            eprintln!("status: {e} ({ctl})");
            std::process::exit(1);
        }
    }
    let observed = backend::detect(Path::new(ctl), Path::new(backend::MODULES_ROOT));
    println!(
        "active={:?} installed={:?}",
        observed.current(),
        observed.installed
    );
}

async fn run(path: &str) {
    let endpoint = vpnhide_core_daemon::ipc_config::EndpointConfig::from_env(Path::new(path))
        .unwrap_or_else(|error| {
            eprintln!("core: invalid IPC configuration: {error}");
            std::process::exit(2)
        });
    // A fresh epoch per run: clients adopt a restarted core through a new connection.
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1);

    // The durable canonical config. Path is overridable via VPNHIDE_CONFIG_PATH
    // so the dev sandbox core never touches the real /data/system file.
    let config_path = config_path_from_env();
    // Private durable operation journal. Overridable via VPNHIDE_JOURNAL_PATH.
    let journal_path = journal_path_from_env();
    let instance =
        match vpnhide_core_daemon::instance::InstanceGuard::state(&config_path, &journal_path) {
            Ok(guard) => guard,
            Err(error) => {
                eprintln!("core: cannot acquire writer ownership: {error}");
                std::process::exit(73);
            }
        };
    // The Native phase's control node. Unset via VPNHIDE_KMOD_CTL = no native write,
    // so the dev sandbox core never touches the real /proc/vpnhide_ctl.
    let kmod_ctl_path = vpnhide_core_daemon::activation::kmod_ctl_path_from_env();
    if let Err(error) = vpnhide_core_daemon::diagnostics::cleanup_interrupted_exports() {
        eprintln!("core: cannot clean interrupted exports: {error}");
    }
    let state = match CoreState::load_with_journal(
        Publisher::new(epoch, StateSnapshot::default()),
        config_path.clone(),
        Some(journal_path.clone()),
        kmod_ctl_path.clone(),
    ) {
        Ok(state) => state,
        Err(e) => {
            eprintln!("core: config load failed on {}: {e}", config_path.display());
            CoreState::degraded(
                Publisher::new(epoch, StateSnapshot::default()),
                e.to_string(),
            )
        }
    };
    state
        .own_instance_guard(instance)
        .expect("one instance guard");
    let operational = state.publisher.current().snapshot.startup_error.is_none();
    // Production selection waits for PackageManager on the boot thread. Host
    // fixtures without boot apply retain their explicit immediate startup path.
    let boot_apply = operational && vpnhide_core_daemon::boot::boot_apply_enabled();
    let mut deferred_native = None;
    let modules = backend::kernel_modules_from_env();
    // The private companion listener must exist before boot selection launches
    // its real Android worker. Host/dev and legacy-only runs have no such endpoint.
    let loader_handle =
        if boot_apply && modules.as_deref() == Some(Path::new(backend::MODULES_ROOT)) {
            modules
                .as_ref()
                .map(|m| m.join("vpnhide_core"))
                .filter(|root| root.join("payloads/manifest.json").is_file())
                .and_then(|root| {
                    let boot_id = vpnhide_loader_ipc::image::bounded_text(
                        Path::new(vpnhide_core_daemon::native_boot::BOOT_ID_PATH),
                        128,
                    )
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                    match vpnhide_core_daemon::zygisk_loader::start(
                        state.loader().clone(),
                        root.clone(),
                        // Colocated compatibility recipient until managed
                        // projection staging supplies a journal-bound target.
                        root,
                        boot_id,
                        epoch,
                    ) {
                        Ok(handle) => Some(handle),
                        Err(error) => {
                            eprintln!("core: loader listener unavailable: {error}");
                            None
                        }
                    }
                })
        } else {
            None
        };
    match vpnhide_core_daemon::native_boot::NativeEnv::from_env(kmod_ctl_path.clone())
        .filter(|_| operational)
    {
        Some(env) if boot_apply => {
            state.defer_native_boot(env.clone(), epoch);
            deferred_native = Some((env, epoch));
        }
        Some(env) => state.start_native_boot(env, epoch),
        None => {
            // Native management disabled (dev sandbox): read-only identity only.
            let observed = backend::detect(
                Path::new(DEFAULT_CTL),
                modules
                    .as_deref()
                    .unwrap_or_else(|| Path::new(backend::MODULES_ROOT)),
            );
            state
                .publisher
                .update(|snapshot| snapshot.runtime.native.observation = observed);
        }
    }

    // A previous run's logcat session died with it (parent-death signal): end it, put its
    // debug logging back, and keep a recording the app has not saved yet.
    if operational {
        state.logcat().recover();
    }

    // Boot policy apply runs on its own thread: it waits for PackageManager without a
    // bound (uid projection must be complete) and for netd's chains, then re-applies
    // Ports at T+30 s. Serving and observation are not blocked meanwhile; mutations
    // serialize with it on the config lane.
    if boot_apply {
        if let Some(dir) = endpoint.app_dir() {
            state.configure_autonomous_diagnostics(dir.to_path_buf());
        }
        let booting = state.clone();
        std::thread::spawn(move || {
            let report = vpnhide_core_daemon::boot::run_boot_with_native(&booting, deferred_native);
            if report.is_applied_ok() {
                let _ = booting.request_diagnostic_run(false);
            }
            booting.start_autonomous_diagnostics();
        });
    }

    // Finish initial channel observation before admitting mutations; startup
    // must not contend with the first request for the KPM control lock.
    //
    // Production: the socket lives in the app's data dir and is re-bound across
    // reinstalls (app_socket). Host/dev: a plain path socket.
    let app_dir = endpoint.app_dir().map(Path::to_path_buf);
    let (handle, app_socket_task) = match &app_dir {
        Some(dir) => {
            let task = tokio::spawn(vpnhide_core_daemon::app_socket::supervise(
                dir.clone(),
                state.clone(),
            ));
            (None, Some(task))
        }
        None => match vpnhide_core_daemon::serve_endpoint(endpoint, state.clone()) {
            Ok(handle) => (Some(handle), None),
            Err(e) => {
                eprintln!("core: bind failed on {path}: {e}");
                std::process::exit(1);
            }
        },
    };
    let path = app_dir
        .as_deref()
        .map(vpnhide_core_daemon::app_socket::socket_path)
        .map_or_else(|| path.to_owned(), |p| p.display().to_string());

    eprintln!(
        "core: epoch={epoch} IPC configured at {path} config={} ({}) journal={} native_ctl={} native={:?} (ctrl-c to stop)",
        config_path.display(),
        if state.has_config() { "loaded" } else { "none" },
        journal_path.display(),
        kmod_ctl_path
            .as_ref()
            .map_or_else(|| "disabled".to_string(), |p| p.display().to_string()),
        state.native_boot_status().map(|s| s.outcome),
    );

    // Observe backend identity and loader evidence independently of foreign VPN
    // presence. Serving and retained diagnostics remain available during refresh.
    let observer_task = tokio::spawn(vpnhide_core_daemon::observer::supervise(state.clone()));

    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = terminate.recv() => {},
    }
    eprintln!("core: shutting down");
    observer_task.abort();
    if let Some(task) = app_socket_task {
        task.abort();
        let _ = task.await;
    }
    if let Some(handle) = handle {
        handle.shutdown_and_unlink();
    }
    state.shutdown();
    if let Some(handle) = loader_handle {
        handle.shutdown_and_unlink();
    }
}

/// One-shot boot path used by the Magisk module before or instead of long-run serve.
fn boot_apply_once() {
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(1);
    let config_path = config_path_from_env();
    let journal_path = journal_path_from_env();
    let instance =
        match vpnhide_core_daemon::instance::InstanceGuard::state(&config_path, &journal_path) {
            Ok(guard) => guard,
            Err(error) => {
                eprintln!("boot-apply: cannot acquire writer ownership: {error}");
                std::process::exit(73);
            }
        };
    let kmod_ctl_path = activation::kmod_ctl_path_from_env();
    let state = match CoreState::load_with_journal(
        Publisher::new(epoch, StateSnapshot::default()),
        config_path.clone(),
        Some(journal_path),
        kmod_ctl_path,
    ) {
        Ok(state) => state,
        Err(e) => {
            eprintln!(
                "boot-apply: config load failed on {}: {e}",
                config_path.display()
            );
            let report = vpnhide_core_daemon::boot::BootApplyReport {
                status: vpnhide_core_daemon::boot::BootApplyStatus::Refused {
                    reason: e.to_string(),
                },
                op: None,
                detail: format!("load failed: {e}"),
            };
            report.write_status_file(&vpnhide_core_daemon::boot::default_boot_status_path());
            std::process::exit(1);
        }
    };
    state
        .own_instance_guard(instance)
        .expect("one instance guard");
    let native =
        vpnhide_core_daemon::native_boot::NativeEnv::from_env(activation::kmod_ctl_path_from_env());
    if let Some(env) = &native {
        state.defer_native_boot(env.clone(), epoch);
    }
    let report =
        vpnhide_core_daemon::boot::run_boot_with_native(&state, native.map(|env| (env, epoch)));
    eprintln!(
        "boot-apply: status={:?} detail={}",
        report.status, report.detail
    );
    state.shutdown();
    match report.status {
        vpnhide_core_daemon::boot::BootApplyStatus::Applied
        | vpnhide_core_daemon::boot::BootApplyStatus::NoIntent => {}
        _ => std::process::exit(2),
    }
}

async fn dump(path: &str) {
    let client = CoreClient::connect(path.to_owned());
    match client.hello().await {
        Ok(epoch) => eprintln!("dump: handshake ok, core epoch={epoch}"),
        Err(e) => {
            eprintln!("dump: handshake failed: {e}");
            std::process::exit(1);
        }
    }
    match client.current().await {
        Ok(p) => println!(
            "epoch={} revision={} config_present={} apps={} backend_active={:?} selected={:?} applied={:?} installed={:?} native_boot={:?}",
            p.epoch,
            p.revision,
            p.snapshot.config.is_some(),
            p.snapshot.config.as_ref().map_or(0, |c| c.apps.len()),
            p.snapshot.runtime.native.observation.current(),
            p.snapshot.runtime.native.selected(),
            p.snapshot.runtime.native.applied(),
            p.snapshot.runtime.native.observation.installed,
            p.snapshot.runtime.native.boot.as_ref().map(|b| &b.outcome),
        ),
        Err(e) => {
            eprintln!("dump: read failed: {e}");
            std::process::exit(1);
        }
    }
}
