//! Expected coverage, independent of observed hook masks or user target lists.
use crate::{NativeCollector, NativeReadActor, RequiredCheck};
use serde::{Deserialize, Serialize};
pub use vpnhide_native_policy::NativeHookFamily as DiagnosticNativeBackend;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeCoverage {
    Absent,
    Backend(DiagnosticNativeBackend),
    Unknown,
}

impl NativeCoverage {
    pub fn twin_collector(self) -> Option<NativeCollector> {
        use DiagnosticNativeBackend::*;
        match self {
            Self::Backend(Kmod | Builtin | Kpm) => Some(NativeCollector::CoreWorker),
            Self::Backend(Zygisk) => Some(NativeCollector::AndroidWorker),
            Self::Absent | Self::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameworkCoverage {
    Absent,
    Disabled,
    Expected,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticContext {
    pub native: NativeCoverage,
    pub framework: FrameworkCoverage,
    pub android_sdk: Option<u32>,
    pub filesystem: bool,
}
impl Default for DiagnosticContext {
    fn default() -> Self {
        Self {
            native: NativeCoverage::Unknown,
            framework: FrameworkCoverage::Unknown,
            android_sdk: None,
            filesystem: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticReader {
    Libc,
    Syscall,
    AndroidFramework,
    Firewall,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoverageReason {
    NativeBackendAbsent,
    FrameworkAbsent,
    FrameworkDisabled,
    FeatureDisabled,
    DirectSyscallBypassesZygisk,
    AndroidApiBelow { minimum: u32 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Applicability {
    Expected,
    OutsideScope { reason: CoverageReason },
    NotApplicable { reason: CoverageReason },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReaderCoverage {
    pub reader: DiagnosticReader,
    pub applicability: Applicability,
}
impl RequiredCheck {
    pub const ALL: [Self; 22] = [
        Self::IoctlFlags,
        Self::IoctlMtu,
        Self::Getifaddrs,
        Self::NetlinkLinks,
        Self::IoctlAddresses,
        Self::BindToDevice,
        Self::NetlinkAddresses,
        Self::NetlinkRoutes,
        Self::NetlinkRules,
        Self::ProcRoutes,
        Self::ProcInterfaces,
        Self::SysInterfaces,
        Self::FrameworkNetworks,
        Self::FrameworkDefaultNetwork,
        Self::FrameworkCapabilities,
        Self::FrameworkLinkProperties,
        Self::FrameworkLegacyInfo,
        Self::FrameworkCallbacks,
        Self::FrameworkPendingIntent,
        Self::PackageVisibility,
        Self::Ports,
        Self::Filesystem,
    ];
    pub const fn framework(self) -> bool {
        matches!(
            self,
            Self::FrameworkNetworks
                | Self::FrameworkDefaultNetwork
                | Self::FrameworkCapabilities
                | Self::FrameworkLinkProperties
                | Self::FrameworkLegacyInfo
                | Self::FrameworkCallbacks
                | Self::FrameworkPendingIntent
                | Self::PackageVisibility
        )
    }
    pub const fn native(self) -> bool {
        !self.framework() && !matches!(self, Self::Ports)
    }
}
impl DiagnosticContext {
    pub fn coverage(self, check: RequiredCheck) -> Vec<ReaderCoverage> {
        use Applicability::*;
        use CoverageReason::*;
        let excluded = |reason| OutsideScope { reason };
        if check == RequiredCheck::Ports {
            return vec![ReaderCoverage {
                reader: DiagnosticReader::Firewall,
                applicability: Expected,
            }];
        }
        if check.framework() {
            let applicability = match self.framework {
                FrameworkCoverage::Absent => excluded(FrameworkAbsent),
                FrameworkCoverage::Disabled => excluded(FrameworkDisabled),
                FrameworkCoverage::Expected | FrameworkCoverage::Unknown => {
                    if check == RequiredCheck::FrameworkPendingIntent
                        && self.android_sdk.is_some_and(|sdk| sdk < 31)
                    {
                        NotApplicable {
                            reason: AndroidApiBelow { minimum: 31 },
                        }
                    } else {
                        Expected
                    }
                }
            };
            return vec![ReaderCoverage {
                reader: DiagnosticReader::AndroidFramework,
                applicability,
            }];
        }
        // These legacy observations currently have a single libc collector.
        // Do not advertise a second read that was never performed.
        let readers: &[_] = if matches!(
            check,
            RequiredCheck::IoctlFlags | RequiredCheck::IoctlMtu | RequiredCheck::NetlinkLinks
        ) {
            &[DiagnosticReader::Libc]
        } else {
            &[DiagnosticReader::Libc, DiagnosticReader::Syscall]
        };
        readers
            .iter()
            .copied()
            .map(|reader| {
                let applicability = if self.native == NativeCoverage::Absent {
                    excluded(NativeBackendAbsent)
                } else if matches!(
                    check,
                    RequiredCheck::Filesystem | RequiredCheck::SysInterfaces
                ) && !self.filesystem
                {
                    excluded(FeatureDisabled)
                } else if self.native == NativeCoverage::Backend(DiagnosticNativeBackend::Zygisk)
                    && reader == DiagnosticReader::Syscall
                {
                    excluded(DirectSyscallBypassesZygisk)
                } else {
                    Expected
                };
                ReaderCoverage {
                    reader,
                    applicability,
                }
            })
            .collect()
    }
    pub fn expects(self, check: RequiredCheck, actor: NativeReadActor) -> bool {
        let reader = match actor {
            NativeReadActor::Libc => DiagnosticReader::Libc,
            NativeReadActor::Syscall => DiagnosticReader::Syscall,
        };
        self.coverage(check)
            .iter()
            .any(|row| row.reader == reader && row.applicability == Applicability::Expected)
    }
    pub fn required(self) -> Vec<RequiredCheck> {
        RequiredCheck::ALL
            .into_iter()
            .filter(|&check| {
                self.coverage(check)
                    .iter()
                    .any(|row| row.applicability == Applicability::Expected)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiagnosticPlan;
    fn context(
        native: NativeCoverage,
        framework: FrameworkCoverage,
        sdk: u32,
    ) -> DiagnosticContext {
        DiagnosticContext {
            native,
            framework,
            android_sdk: Some(sdk),
            filesystem: false,
        }
    }
    #[test]
    fn four_native_families_have_the_same_groups_but_distinct_syscall_coverage() {
        use DiagnosticNativeBackend::*;
        use RequiredCheck::*;
        let native_groups = [
            IoctlFlags,
            IoctlMtu,
            Getifaddrs,
            NetlinkLinks,
            IoctlAddresses,
            BindToDevice,
            NetlinkAddresses,
            NetlinkRoutes,
            NetlinkRules,
            ProcRoutes,
            ProcInterfaces,
        ];
        for backend in [Kmod, Builtin, Kpm, Zygisk] {
            let input = context(
                NativeCoverage::Backend(backend),
                FrameworkCoverage::Absent,
                37,
            );
            let plan = DiagnosticPlan::for_context(input);
            assert_eq!(
                input.native.twin_collector(),
                Some(if backend == Zygisk {
                    NativeCollector::AndroidWorker
                } else {
                    NativeCollector::CoreWorker
                })
            );
            assert_eq!(plan.required.len(), 12);
            for check in native_groups {
                assert!(plan.required.contains(&check));
                assert!(input.expects(check, NativeReadActor::Libc));
                assert_eq!(
                    input.expects(check, NativeReadActor::Syscall),
                    backend != Zygisk && !matches!(check, IoctlFlags | IoctlMtu | NetlinkLinks)
                );
            }
            assert!(plan.required.contains(&Ports));
            assert!(!plan.required.contains(&FrameworkCapabilities));
            assert!(!plan.required.contains(&Filesystem));
        }
    }
    #[test]
    fn framework_only_old_android_and_unknown_inputs_cannot_silently_shrink_expected_hooks() {
        let mut input = context(NativeCoverage::Absent, FrameworkCoverage::Expected, 37);
        assert_eq!(input.required().len(), 9);
        assert!(input.required().iter().all(|check| !check.native()));
        input.android_sdk = Some(30);
        assert_eq!(input.required().len(), 8);
        assert_eq!(
            input.coverage(RequiredCheck::FrameworkPendingIntent),
            vec![ReaderCoverage {
                reader: DiagnosticReader::AndroidFramework,
                applicability: Applicability::NotApplicable {
                    reason: CoverageReason::AndroidApiBelow { minimum: 31 }
                },
            }]
        );
        input.android_sdk = None;
        assert_eq!(input.required().len(), 9);
        assert_eq!(DiagnosticContext::default().required().len(), 20);
        input.native = NativeCoverage::Backend(DiagnosticNativeBackend::Kpm);
        input.framework = FrameworkCoverage::Unknown;
        assert_eq!(input.required().len(), 20);
        input.filesystem = true;
        assert_eq!(input.required().len(), 22);
    }
}
