//! One-shot, app-private hook report. It is diagnostic context only, never
//! authorization to load a module or evidence that a VPN signal was hidden.

pub const WORKER_PROCESS: &str = "dev.okhsunrog.vpnhide:diagnostics";
/// Device-protected cache is available before the first unlock. The main
/// app's legacy status file must not overwrite a worker's observation.
pub const WORKER_FILE: &str = "/data/user_de/0/dev.okhsunrog.vpnhide/cache/vpnhide_zygisk_active";

/// Field 22 of /proc/<pid>/stat. The process name can contain spaces and ')'.
pub fn process_start_ticks(stat: &str, pid: u32) -> Option<u64> {
    stat.strip_prefix(&format!("{pid} ("))?
        .rsplit_once(") ")?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookReport {
    pub generation: Option<u64>,
    pub requested: u32,
    /// Zero means install_hooks returned an error and rolled back.
    pub installed: u32,
}

impl HookReport {
    /// Shared with the main-process heartbeat. The worker adds its birth
    /// time so a reused PID cannot inherit a previous launch's report.
    pub fn encode(self, boot: &str, pid: u32, start: Option<u64>) -> String {
        let generation = self.generation.map(|v| v.to_string()).unwrap_or_default();
        let mut text = format!(
            "authorization_generation={generation}\nboot_id={boot}\npid={pid}\nrequested_hooks={:x}\ninstalled_hooks={:x}\n",
            self.requested, self.installed
        );
        if let Some(ticks) = start {
            text.push_str(&format!("start_ticks={ticks}\n"));
        }
        text
    }

    pub fn for_worker(text: &str, boot: &str, pid: u32, start: u64) -> Option<Self> {
        let field = |key| {
            text.lines()
                .filter_map(|s| s.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        if boot.is_empty()
            || field("boot_id")? != boot
            || field("pid")?.parse::<u32>().ok()? != pid
            || field("start_ticks")?.parse::<u64>().ok()? != start
        {
            return None;
        }
        let generation = match field("authorization_generation")? {
            "" => None,
            s => Some(s.parse().ok()?),
        };
        let requested = u32::from_str_radix(field("requested_hooks")?, 16).ok()?;
        let installed = u32::from_str_radix(field("installed_hooks")?, 16).ok()?;
        (requested != 0 && installed & !requested == 0).then_some(Self {
            generation,
            requested,
            installed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_does_not_reuse_main_or_previous_process_status() {
        let report = HookReport {
            generation: Some(12),
            requested: 31,
            installed: 17,
        };
        let read = |s: &str| HookReport::for_worker(s, "boot", 42, 81);
        assert_eq!(read(&report.encode("boot", 42, Some(81))), Some(report));
        assert_eq!(read(&report.encode("boot", 42, None)), None);
        for (boot, pid, start) in [("old", 42, 81), ("boot", 41, 81), ("boot", 42, 80)] {
            assert_eq!(read(&report.encode(boot, pid, Some(start))), None);
        }
        let raw =
            "boot_id=boot\npid=42\nstart_ticks=81\nauthorization_generation=\nrequested_hooks=1f\n";
        assert_eq!(read(raw), None);
        assert_eq!(read(&format!("{raw}installed_hooks=20\n")), None);
        assert_eq!(
            read(&format!("{raw}installed_hooks=0\n")),
            Some(HookReport {
                generation: None,
                requested: 31,
                installed: 0,
            })
        );
    }
}
