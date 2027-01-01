//! A private Core child for kernel diagnostics. No APK/RPC caller can launch it
//! with Core credentials or use its inherited SELinux context.
use super::boot_time::{BootDeadline, BootInstant};
use super::process;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::{fs::MetadataExt, net::UnixStream, process::CommandExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use vpnhide_diagnostic_model::{DiagnosticThreadIdentity, NativeMeasurement, RouteFixtureSpec};

const INET_GID: libc::gid_t = 3003;
const FRAME_LIMIT: usize = 512 * 1024;

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn drop_privileges(uid: u32, gid: u32, parent: libc::pid_t) -> io::Result<()> {
    #[repr(C)]
    struct CapHeader {
        version: u32,
        pid: i32,
    }
    let header = CapHeader {
        version: 0x2008_0522,
        pid: 0,
    };
    let caps = [0u32; 6]; // Effective, permitted and inheritable, two words each.
    // This also runs between fork and exec. Keep it to credential syscalls.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            || libc::setgroups(1, &INET_GID) != 0
            || libc::setresgid(gid, gid, gid) != 0
            || libc::setresuid(uid, uid, uid) != 0
            || libc::syscall(libc::SYS_capset, &header, caps.as_ptr()) != 0
            || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0
        {
            return Err(io::Error::last_os_error());
        }
        if libc::getppid() != parent {
            return Err(io::Error::from_raw_os_error(libc::ESRCH));
        }
    }
    Ok(())
}

fn no_new_privs_consistent(child: &str) -> io::Result<bool> {
    // Both prctl checks are mandatory: we set the flag before exec and the
    // child reads it back before signalling readiness. Older kernels (4.4,
    // 4.9) do not expose this field in procfs for any process.
    if let Some(value) = child.lines().find_map(|s| s.strip_prefix("NoNewPrivs:")) {
        return Ok(value.trim() == "1");
    }
    let parent = process::bounded_text(Path::new("/proc/self/status"), 16 * 1024)?;
    Ok(!parent.lines().any(|s| s.starts_with("NoNewPrivs:")))
}

fn identity(
    pid: u32,
    uid: u32,
    gid: u32,
    context: Option<&str>,
) -> io::Result<DiagnosticThreadIdentity> {
    let proc = Path::new("/proc");
    let birth = process::process_identity(proc, pid)?;
    let process = proc.join(pid.to_string());
    let status = process::bounded_text(&process.join("status"), 16 * 1024)?;
    let field = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .unwrap_or("")
            .trim()
    };
    let matches_ids = |key, id| {
        field(key)
            .split_whitespace()
            .map(|value| value.parse::<u32>().ok())
            .eq([Some(id); 4])
    };
    let net = |p: &Path| std::fs::metadata(p).map(|m| (m.dev(), m.ino()));
    if !matches_ids("Uid:", uid)
        || !matches_ids("Gid:", gid)
        || field("Groups:") != "3003"
        || field("Threads:") != "1"
        || !no_new_privs_consistent(&status)?
        || ["CapInh:", "CapPrm:", "CapEff:", "CapAmb:"]
            .into_iter()
            .any(|key| u64::from_str_radix(field(key), 16) != Ok(0))
        || net(&process.join("ns/net"))? != net(Path::new("/proc/self/ns/net"))?
    {
        return Err(io::Error::other(
            "kernel diagnostic child identity mismatch",
        ));
    }
    if (if let Some(context) = context {
        process::bounded_text(&process.join("attr/current"), 256)?.trim_end_matches(['\0', '\n'])
            != context
    } else {
        false
    }) || process::process_identity(proc, pid)? != birth
    {
        return Err(io::Error::other(
            "kernel diagnostic child SELinux context mismatch",
        ));
    }
    Ok(DiagnosticThreadIdentity {
        uid,
        pid,
        tid: pid,
        process_start_ticks: birth.start_ticks,
        thread_start_ticks: birth.start_ticks,
    })
}

fn frame(writer: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > FRAME_LIMIT {
        return Err(io::Error::other("kernel diagnostic frame exceeds limit"));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

fn receive<T: serde::de::DeserializeOwned>(reader: &mut impl Read) -> io::Result<T> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > FRAME_LIMIT {
        return Err(io::Error::other("invalid kernel diagnostic frame length"));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}

struct DeadlineReader<'a> {
    stream: &'a UnixStream,
    deadline: BootDeadline,
}
impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let slice = self
                .deadline
                .wait_slice(BootInstant::now()?)
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "kernel diagnostic child deadline")
                })?;
            self.stream.set_read_timeout(Some(slice))?;
            match self.stream.read(buf) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                value => return value,
            }
        }
    }
}

fn spawn_collector(uid: u32, gid: u32) -> io::Result<(ChildGuard, UnixStream)> {
    if uid < 10_000 || gid == 0 || unsafe { libc::geteuid() } != 0 {
        return Err(io::Error::other(
            "kernel diagnostics require Core and an app identity",
        ));
    }
    let parent = unsafe { libc::getpid() };
    let (socket, other) = UnixStream::pair()?;
    socket.set_write_timeout(Some(Duration::from_millis(250)))?;
    let mut command = Command::new("/proc/self/exe");
    command
        .arg(TWIN_MODE)
        .env_clear()
        .stdin(Stdio::from(OwnedFd::from(other.try_clone()?)))
        .stdout(Stdio::from(OwnedFd::from(other)))
        .stderr(Stdio::null());
    // SAFETY: only async-signal-safe credential and parent-death syscalls.
    unsafe {
        command.pre_exec(move || drop_privileges(uid, gid, parent));
    }
    let child = ChildGuard(vpnhide_bounded_process::spawn(&mut command)?);
    drop(command);
    Ok((child, socket))
}

fn selinux_context() -> io::Result<String> {
    let context = process::bounded_text(Path::new("/proc/self/attr/current"), 256)?
        .trim_end_matches(['\0', '\n'])
        .to_owned();
    if !context.starts_with("u:r:") {
        return Err(io::Error::other("Core SELinux context unavailable"));
    }
    Ok(context)
}

fn check_worker_credentials() -> io::Result<()> {
    if unsafe { libc::geteuid() } < 10_000
        || unsafe { libc::prctl(libc::PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) } != 1
    {
        return Err(io::Error::other(
            "invalid kernel diagnostic worker credentials",
        ));
    }
    Ok(())
}

fn observe_probes(interface: &str, routes: Option<&RouteFixtureSpec>) -> NativeMeasurement {
    let mut sample = vpnhide_checks::fixture::observe(interface);
    sample.routes = routes
        .map(|spec| vpnhide_checks::route::observe_worker(spec.rule_uid.is_some()).scoped(spec));
    sample
}

mod twin;
pub use twin::{TWIN_MODE, TwinMeasurements, observe_twin, twin_worker};

#[cfg(test)]
mod tests {
    #[test]
    fn a_missing_proc_field_must_also_be_missing_for_core() {
        use super::no_new_privs_consistent;
        assert!(no_new_privs_consistent("NoNewPrivs:\t1\n").unwrap());
        assert!(!no_new_privs_consistent("NoNewPrivs:\t0\n").unwrap());
        assert!(!no_new_privs_consistent("NoNewPrivs:\n").unwrap());
        let parent = std::fs::read_to_string("/proc/self/status").unwrap();
        assert_eq!(
            no_new_privs_consistent("Threads:\t1\n").unwrap(),
            !parent.lines().any(|line| line.starts_with("NoNewPrivs:"))
        );
    }
}
