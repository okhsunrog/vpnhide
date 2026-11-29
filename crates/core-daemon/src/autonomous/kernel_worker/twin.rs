//! Two protected reads from the same verified Core child.
use super::*;
use vpnhide_diagnostic_model::NativeFixtureSpec;

pub const TWIN_MODE: &str = "diagnostic-kernel-twin-witness";

pub struct TwinMeasurements {
    pub(in crate::autonomous) identity: DiagnosticThreadIdentity,
    pub(in crate::autonomous) selinux_context: String,
    pub vpn: NativeMeasurement,
    pub twin: NativeMeasurement,
}

pub fn observe_twin(
    uid: u32,
    gid: u32,
    vpn: &NativeFixtureSpec,
    twin: &NativeFixtureSpec,
    routes: Option<&RouteFixtureSpec>,
) -> io::Result<TwinMeasurements> {
    let context = if cfg!(target_os = "android") {
        Some(selinux_context()?)
    } else {
        None
    };
    let deadline = BootDeadline::from_now(Duration::from_secs(15))?;
    let (child, socket) = spawn_collector(TWIN_MODE, uid, gid)?;
    let pid = child.0.id();
    let mut reader = DeadlineReader {
        stream: &socket,
        deadline,
    };
    if !receive::<bool>(&mut reader)? {
        return Err(io::Error::other("twin witness did not become ready"));
    }
    let admitted = identity(pid, uid, gid, context.as_deref())?;
    frame(&mut &socket, &(vpn, twin, routes))?;
    let vpn: NativeMeasurement = receive(&mut reader)?;
    let twin: NativeMeasurement = receive(&mut reader)?;
    if identity(pid, uid, gid, context.as_deref())? != admitted
        || !vpn.bounded_for_routes(routes)
        || !twin.bounded_for_routes(None)
    {
        return Err(io::Error::other("invalid twin witness or sample"));
    }
    frame(&mut &socket, &true)?;
    Ok(TwinMeasurements {
        identity: admitted,
        selinux_context: context.unwrap_or_default(),
        vpn,
        twin,
    })
}

#[cfg(feature = "fixture-oracle")]
pub fn observe_reference(
    backend: u32,
    uid: u32,
    gid: u32,
    name: &str,
    routes: &RouteFixtureSpec,
) -> io::Result<(NativeMeasurement, NativeMeasurement)> {
    let context = if cfg!(target_os = "android") {
        Some(selinux_context()?)
    } else {
        None
    };
    let pair = observe_with_context(backend, uid, gid, name, Some(routes), context)?;
    Ok((pair.raw, pair.protected))
}

pub fn twin_worker() -> io::Result<()> {
    check_worker_credentials()?;
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    frame(&mut output, &true)?;
    let (vpn, twin, routes): (
        NativeFixtureSpec,
        NativeFixtureSpec,
        Option<RouteFixtureSpec>,
    ) = receive(&mut input)?;
    if !vpn.valid()
        || !twin.valid_twin()
        || twin.session != NativeFixtureSpec::twin_session(vpn.session)
        || twin.interface.index == vpn.interface.index
        || routes.as_ref().is_some_and(|routes| {
            !routes.valid()
                || routes.session != vpn.session
                || routes
                    .rule_uid
                    .is_some_and(|uid| uid != unsafe { libc::geteuid() })
        })
    {
        return Err(io::Error::other("invalid kernel twin fixture"));
    }
    frame(
        &mut output,
        &observe_probes(&vpn.interface.name, routes.as_ref()),
    )?;
    frame(&mut output, &observe_probes(&twin.interface.name, None))?;
    let _: bool = receive(&mut input)?;
    Ok(())
}
