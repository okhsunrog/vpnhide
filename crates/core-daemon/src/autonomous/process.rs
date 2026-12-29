//! Identify Android workers by PID and kernel start time. A recycled PID,
//! an unrelated app process or a process with a different parent cannot join a run.
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(super) const WORKER_PROCESS: &str = "dev.okhsunrog.vpnhide:diagnostics";

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn bounded_text(path: &Path, limit: u64) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(invalid("process evidence exceeds budget"));
    }
    Ok(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProcessIdentity {
    pub pid: u32,
    pub start_ticks: u64,
}

pub(super) fn process_identity(proc_root: &Path, pid: u32) -> io::Result<ProcessIdentity> {
    if pid == 0 {
        return Err(invalid("invalid process id"));
    }
    let stat = bounded_text(&proc_root.join(pid.to_string()).join("stat"), 8192)?;
    let prefix = format!("{pid} (");
    if !stat.starts_with(&prefix) {
        return Err(invalid("process stat identity differs"));
    }
    let (_, fields) = stat
        .rsplit_once(") ")
        .ok_or_else(|| invalid("invalid process stat"))?;
    let start_ticks = fields
        .split_whitespace()
        .nth(19)
        .ok_or_else(|| invalid("missing process starttime"))?
        .parse()
        .map_err(|_| invalid("invalid process starttime"))?;
    Ok(ProcessIdentity { pid, start_ticks })
}

pub(crate) fn parent_zygote(
    proc_root: &Path,
    child: ProcessIdentity,
) -> io::Result<ProcessIdentity> {
    parent_zygote_owned(proc_root, child, 0)
}
fn parent_zygote_owned(
    proc_root: &Path,
    child: ProcessIdentity,
    owner: u32,
) -> io::Result<ProcessIdentity> {
    let stat = bounded_text(&proc_root.join(child.pid.to_string()).join("stat"), 8192)?;
    let (_, fields) = stat
        .rsplit_once(") ")
        .ok_or_else(|| invalid("invalid child stat"))?;
    let parent: u32 = fields
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| invalid("missing zygote parent"))?
        .parse()
        .map_err(|_| invalid("invalid zygote parent"))?;
    let path = proc_root.join(parent.to_string());
    if fs::metadata(&path)?.uid() != owner {
        return Err(invalid("parent is not root zygote"));
    }
    let cmdline = bounded_text(&path.join("cmdline"), 256)?;
    if !matches!(
        cmdline.split('\0').next(),
        Some("zygote" | "zygote32" | "zygote64")
    ) {
        return Err(invalid("parent is not a zygote"));
    }
    process_identity(proc_root, parent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kernel_starttime_is_bounded_and_bound_to_pid() {
        let identity = process_identity(Path::new("/proc"), std::process::id()).unwrap();
        assert_eq!(identity.pid, std::process::id());
        assert!(identity.start_ticks > 0);
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("123")).unwrap();
        let suffix = (0..20).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");
        fs::write(
            root.path().join("123/stat"),
            format!("123 (name) tricky ) {suffix}"),
        )
        .unwrap();
        assert_eq!(process_identity(root.path(), 123).unwrap().start_ticks, 19);
        fs::write(root.path().join("123/stat"), format!("456 (name) {suffix}")).unwrap();
        assert!(process_identity(root.path(), 123).is_err());
        fs::write(root.path().join("123/stat"), "x".repeat(8193)).unwrap();
        assert!(process_identity(root.path(), 123).is_err());
    }
}
