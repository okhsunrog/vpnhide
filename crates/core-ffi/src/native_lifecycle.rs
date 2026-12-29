use vpnhide_core_rpc as rpc;
macro_rules! mirror_enum {
    ($local:ident,$remote:ident,$($variant:ident),+ $(,)?) => {
        #[derive(Debug,Clone,PartialEq,Eq,uniffi::Enum)]
        pub enum $local {$($variant),+}
        impl From<rpc::$remote> for $local {
            fn from(value:rpc::$remote)->Self {match value {$(rpc::$remote::$variant=>Self::$variant),+}}
        }
    };
}
mirror_enum!(
    CoreZygiskPublication,
    ZygiskPublication,
    NotObserved,
    Matching,
    Absent,
    Different,
    Unknown,
    PriorBoot
);
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreZygiskAuthorizationRef {
    pub operation: u64,
    pub boot_id: String,
    pub generation: u64,
    pub policy_sha256: String,
    pub directory_device: u64,
    pub directory_inode: u64,
}
impl From<rpc::ZygiskAuthorizationRef> for CoreZygiskAuthorizationRef {
    fn from(v: rpc::ZygiskAuthorizationRef) -> Self {
        Self {
            operation: v.operation,
            boot_id: v.boot_id,
            generation: v.generation,
            policy_sha256: v.policy_sha256,
            directory_device: v.directory_device,
            directory_inode: v.directory_inode,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreZygiskLifecycle {
    pub expected: CoreZygiskAuthorizationRef,
    pub core_epoch: u64,
    pub observed_at_boot_ms: Option<u64>,
    pub publication: CoreZygiskPublication,
}
impl From<rpc::ZygiskLifecycle> for CoreZygiskLifecycle {
    fn from(v: rpc::ZygiskLifecycle) -> Self {
        Self {
            expected: v.expected.into(),
            core_epoch: v.core_epoch,
            observed_at_boot_ms: v.observed_at_boot_ms,
            publication: v.publication.into(),
        }
    }
}

mirror_enum!(
    CoreZygiskRevocationState,
    ZygiskRevocationState,
    Running,
    Confirmed,
    Unknown
);
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreZygiskRevocationStatus {
    pub operation: Option<u64>,
    pub current_boot: String,
    pub authorization: CoreZygiskAuthorizationRef,
    pub state: CoreZygiskRevocationState,
}
impl From<rpc::ZygiskRevocationStatus> for CoreZygiskRevocationStatus {
    fn from(v: rpc::ZygiskRevocationStatus) -> Self {
        Self {
            operation: v.operation,
            current_boot: v.current_boot,
            authorization: v.authorization.into(),
            state: v.state.into(),
        }
    }
}
