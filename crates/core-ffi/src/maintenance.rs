//! Read back previously accepted replacements and verify new installer downloads.
use vpnhide_core_rpc as rpc;

macro_rules! project_enum {
    ($name:ident,$($variant:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
        pub enum $name { $($variant),+ }
        impl From<rpc::$name> for $name {
            fn from(v:rpc::$name)->Self {match v {$(rpc::$name::$variant=>Self::$variant),+}}
        }
    };
}
project_enum!(
    CoreMaintenanceStage,
    Accepted,
    Dispatching,
    VerifyingStaged,
    RetiringLegacy,
    PendingRestart,
    Verified,
    FailedKnown,
    Unknown
);
project_enum!(
    CoreMaintenanceFailure,
    InvalidPackage,
    ManagerUnavailable,
    ManagerChanged,
    LiveImageChanged,
    StagedImageMissing,
    StagedImageInvalid,
    LegacyChanged,
    DispatchUncertain,
    StorageUncertain,
    InterruptedBeforeDispatch,
    BootMismatch,
    RunningImageMismatch,
    Compatibility
);
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreMaintenanceStatus {
    pub operation: u64,
    pub target_commit: String,
    pub stage: CoreMaintenanceStage,
    pub failure: Option<CoreMaintenanceFailure>,
}
impl From<rpc::CoreMaintenanceStatus> for CoreMaintenanceStatus {
    fn from(v: rpc::CoreMaintenanceStatus) -> Self {
        Self {
            operation: v.operation.0,
            target_commit: v.target_commit,
            stage: v.stage.into(),
            failure: v.failure.map(Into::into),
        }
    }
}

/// The UI never picks an arbitrary archive. Bind both downloads and the
/// first-install target bundled in the APK to the same compiled authority.
#[uniffi::export]
pub fn authenticate_core_download(
    descriptor: Vec<u8>,
) -> Option<std::sync::Arc<SignedCoreDownload>> {
    let (trust, minimum) = vpnhide_package_trust::TrustStore::compiled_install_authority().ok()?;
    let verified = trust.authenticate(&descriptor).ok()?;
    verified.require_build_at_least(minimum.get()).ok()?;
    verified
        .require_compatible(
            rpc::PROTOCOL_VERSION,
            vpnhide_build_contract::JOURNAL_VERSION,
        )
        .ok()?;
    Some(std::sync::Arc::new(SignedCoreDownload(verified)))
}

#[derive(uniffi::Object)]
pub struct SignedCoreDownload(vpnhide_package_trust::VerifiedDescriptor);

#[uniffi::export]
impl SignedCoreDownload {
    pub fn package_bytes(&self) -> u64 {
        self.0.descriptor().package_bytes
    }

    pub fn package_hash(&self) -> String {
        self.0.descriptor().package_sha256.clone()
    }

    pub fn verify_file(&self, path: String) -> bool {
        std::fs::File::open(path).is_ok_and(|file| self.0.verify_package(file).is_ok())
    }

    pub fn property_bytes(&self) -> u32 {
        self.0.descriptor().runtime.module_prop.bytes as u32
    }

    /// Only read module.prop from a package after verify_file succeeded.
    /// An announcement is an address. Never accept a different signed Core
    /// as the version the user just chose to install.
    pub fn matches_version(&self, properties: Vec<u8>, version: String) -> bool {
        let d = self.0.descriptor();
        if d.runtime.module_prop.verify(&properties[..]).is_err() {
            return false;
        }
        let Ok(text) = std::str::from_utf8(&properties) else {
            return false;
        };
        let Ok(fields) = vpnhide_artifact_model::module_prop::parse(text) else {
            return false;
        };
        fields.get("id") == Some(&d.module_id)
            && fields
                .get("version")
                .is_some_and(|label| label.strip_prefix('v').unwrap_or(label) == version)
    }
}

#[uniffi::export]
pub fn core_replacement_envelope_limit() -> u32 {
    vpnhide_package_trust::MAX_ENVELOPE_BYTES as u32
}

#[derive(uniffi::Enum)]
pub enum CoreRemovalResult {
    PendingReboot,
    Busy,
    Changed,
    PendingUpdate,
    LegacyModules,
    UnverifiedInstall,
    CleanupFailed,
    NotScheduled,
    Incomplete,
}

impl From<vpnhide_core_rpc::RemovalResult> for CoreRemovalResult {
    fn from(value: vpnhide_core_rpc::RemovalResult) -> Self {
        use vpnhide_core_rpc::RemovalResult as R;
        match value {
            R::PendingReboot => Self::PendingReboot,
            R::Busy => Self::Busy,
            R::Changed => Self::Changed,
            R::PendingUpdate => Self::PendingUpdate,
            R::LegacyModules => Self::LegacyModules,
            R::UnverifiedInstall => Self::UnverifiedInstall,
            R::CleanupFailed => Self::CleanupFailed,
            R::NotScheduled => Self::NotScheduled,
            R::Incomplete => Self::Incomplete,
        }
    }
}
