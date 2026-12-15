//! Proof from Core's own capability-free process, separate from Android app
//! access. Summarize checks qualified by the admitted process's control reads.
use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KernelFilterStatus {
    Unverified,
    Proven,
    Leaked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KernelFilterResult {
    pub identity: DiagnosticThreadIdentity,
    pub selinux_context: String,
    pub netlink_links: KernelFilterStatus,
    pub proc_interfaces: KernelFilterStatus,
    pub proc_routes: KernelFilterStatus,
}

impl KernelFilterResult {
    pub fn from_twin(
        identity: DiagnosticThreadIdentity,
        selinux_context: String,
        native: &ScopedNativeResult,
        proc_interfaces: &ScopedProcInterfaceResult,
        routes: &ScopedRouteResult,
    ) -> Self {
        use KernelFilterStatus::*;
        let link = NativeCheck::NetlinkGetlink;
        let netlink_links = match native {
            ScopedNativeResult::Proven { checks } if checks.contains(&link) => Proven,
            ScopedNativeResult::Leaked { checks, .. } if checks.contains(&link) => Leaked,
            ScopedNativeResult::Unverified { observed_leaks, .. }
                if observed_leaks.contains(&link) =>
            {
                Leaked
            }
            _ => Unverified,
        };
        let status = |leaked, proven| match (leaked, proven) {
            (true, _) => Leaked,
            (_, true) => Proven,
            _ => Unverified,
        };
        let proc_routes = RouteCheck::required()
            .into_iter()
            .filter(|check| check.surface.proc_route());
        Self {
            identity,
            selinux_context,
            netlink_links,
            proc_interfaces: status(
                !proc_interfaces.leaked.is_empty(),
                proc_interfaces.complete(),
            ),
            proc_routes: status(
                routes.leaked.iter().any(|check| check.surface.proc_route()),
                proc_routes
                    .into_iter()
                    .all(|check| routes.proven.contains(&check)),
            ),
        }
    }
}
