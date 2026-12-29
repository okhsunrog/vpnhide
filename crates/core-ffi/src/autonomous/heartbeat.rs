use std::fs;
use std::io::Read;
use std::path::Path;

use vpnhide_diagnostic_model::{self as model, ZygiskHeartbeat};
use vpnhide_protocol::zygisk_heartbeat::{HookReport, WORKER_FILE, process_start_ticks};

enum_map!(
    CoreZygiskHookStatus,
    ZygiskHookStatus,
    Missing,
    Failed,
    Partial,
    Installed
);

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreZygiskHeartbeat {
    pub status: CoreZygiskHookStatus,
    pub generation: Option<u64>,
    pub requested_hooks: Option<u32>,
    pub installed_hooks: Option<u32>,
}

impl From<ZygiskHeartbeat> for CoreZygiskHeartbeat {
    fn from(value: ZygiskHeartbeat) -> Self {
        let (generation, requested_hooks, installed_hooks) = match value {
            ZygiskHeartbeat::Missing => (None, None, None),
            ZygiskHeartbeat::Reported {
                generation,
                requested_hooks,
                installed_hooks,
            } => (generation, Some(requested_hooks), Some(installed_hooks)),
        };
        Self {
            status: value.status().into(),
            generation,
            requested_hooks,
            installed_hooks,
        }
    }
}

/// The unprivileged worker consumes its own one-shot cache entry. Core never
/// opens an app-controlled path for this report. Losing the file cannot abort
/// or alter the network measurements.
pub(super) fn take_worker_heartbeat() -> ZygiskHeartbeat {
    read_worker_report(Path::new(WORKER_FILE)).map_or(ZygiskHeartbeat::Missing, |report| {
        ZygiskHeartbeat::Reported {
            generation: report.generation,
            requested_hooks: report.requested,
            installed_hooks: report.installed,
        }
    })
}

fn read_worker_report(path: &Path) -> Option<HookReport> {
    const MAX_BYTES: u64 = 4096;
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let _ = fs::remove_file(path);
    let mut text = String::new();
    if file.take(MAX_BYTES + 1).read_to_string(&mut text).ok()? as u64 > MAX_BYTES {
        return None;
    }
    let pid = std::process::id();
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let start = process_start_ticks(&fs::read_to_string("/proc/self/stat").ok()?, pid)?;
    HookReport::for_worker(&text, boot.trim(), pid, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consume_only_this_launch_and_ignore_bad_cache_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("heartbeat");
        let pid = std::process::id();
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
        let start =
            process_start_ticks(&fs::read_to_string("/proc/self/stat").unwrap(), pid).unwrap();
        let report = HookReport {
            generation: Some(14),
            requested: 3,
            installed: 1,
        };
        let text = report.encode(boot.trim(), pid, Some(start));
        for invalid in [
            report.encode(boot.trim(), pid, Some(start + 1)),
            format!("{text}{}", "a".repeat(4096)),
            "broken".into(),
        ] {
            fs::write(&path, invalid).unwrap();
            assert_eq!(read_worker_report(&path), None);
        }
        fs::write(&path, text).unwrap();
        assert_eq!(read_worker_report(&path), Some(report));
        assert_eq!(read_worker_report(&path), None);
    }
}
