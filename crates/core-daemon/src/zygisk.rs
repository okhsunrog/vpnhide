//! Publish the existing Zygisk control-v2 file through a verified module directory.
//! Injection and per-process hook measurements remain in their existing contexts.
pub(crate) mod installation;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use vpnhide_protocol::zygisk_activation::{
    MAX_MODULE_PROP_BYTES, Recipient, recipient_from_manifest,
};

/// No default before ownership cutover; merely installing the artifact does not
/// authorize a second writer next to the legacy service.
pub const MODULE_ENV: &str = "VPNHIDE_ZYGISK_MODULE";

pub fn module_from_env() -> Option<PathBuf> {
    std::env::var_os(MODULE_ENV)
        .filter(|p| !p.is_empty())
        .map(Into::into)
}

pub struct ZygiskTarget {
    path: PathBuf,
    directory: File,
    access: Access,
}

enum Access {
    Published,
    /// Discovery was withdrawn in this boot. The existing provider must
    /// retain the same directory and this boot's previously confirmed policy.
    Withdrawing {
        owner: (u64, u64),
        boot: String,
    },
    Revoke,
}

#[derive(Debug)]
pub enum PublishError {
    BeforeWrite(String),
    /// Publication/durability was attempted without established completion.
    Unknown(String),
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn entry_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

impl ZygiskTarget {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_mode(path, Access::Published)
    }
    pub(crate) fn withdrawing(path: &Path, owner: (u64, u64), boot: &str) -> Result<Self, String> {
        Self::open_mode(
            path,
            Access::Withdrawing {
                owner,
                boot: boot.into(),
            },
        )
    }
    pub(crate) fn for_revocation(path: &Path) -> Result<Self, String> {
        Self::open_mode(path, Access::Revoke)
    }
    fn open_mode(path: &Path, access: Access) -> Result<Self, String> {
        let target = Self {
            path: path.to_owned(),
            directory: open_directory(path).map_err(|e| e.to_string())?,
            access,
        };
        target.verify()?;
        Ok(target)
    }

    pub(crate) fn identity(&self) -> Result<(u64, u64), String> {
        let metadata = self.directory.metadata().map_err(|e| e.to_string())?;
        Ok((metadata.dev(), metadata.ino()))
    }

    pub(crate) fn revalidate_identity(&self) -> Result<(u64, u64), String> {
        self.verify()?;
        self.identity()
    }

    pub(crate) fn bundled(&self) -> Result<bool, String> {
        Ok(matches!(
            self.verify()?,
            Recipient::Authorized | Recipient::Managed
        ))
    }

    fn pinned_path(&self) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.directory.as_raw_fd()))
    }

    fn verify(&self) -> Result<Recipient, String> {
        let current = open_directory(&self.path).map_err(|e| e.to_string())?;
        let old = self.directory.metadata().map_err(|e| e.to_string())?;
        let new = current.metadata().map_err(|e| e.to_string())?;
        if (old.dev(), old.ino()) != (new.dev(), new.ino()) {
            return Err("Zygisk module directory changed during activation".into());
        }
        let root = self.pinned_path();
        if !matches!(self.access, Access::Revoke)
            && (entry_exists(&root.join("disable"))? || entry_exists(&root.join("remove"))?)
        {
            return Err("Zygisk module is disabled or scheduled for removal".into());
        }
        let manifest = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(root.join("module.prop"))
            .map_err(|e| e.to_string())?;
        if !manifest.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("Zygisk module manifest is not a regular file".into());
        }
        let mut bytes = Vec::new();
        manifest
            .take(MAX_MODULE_PROP_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let recipient = recipient_from_manifest(&bytes)
            .ok_or("Zygisk recipient identity or activation contract is incompatible")?;
        if matches!(self.access, Access::Revoke) {
            return if matches!(recipient, Recipient::Authorized | Recipient::Managed) {
                Ok(recipient)
            } else {
                Err("revocation requires bundled authorization contract".into())
            };
        }
        let libraries = root.join("zygisk");
        if let Access::Withdrawing { owner, boot } = &self.access {
            if recipient != Recipient::Authorized
                || self.identity()? != *owner
                || entry_exists(&libraries)?
                || self.read_grant(boot)?.is_none()
            {
                return Err("withdrawing Zygisk owner or boot grant changed".into());
            }
            return Ok(recipient);
        }
        if !fs::symlink_metadata(&libraries)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_dir()
        {
            return Err("Zygisk library directory is not a directory".into());
        }
        let mut found = false;
        for abi in [crate::payloads::Abi::Arm64, crate::payloads::Abi::Arm32] {
            let path = libraries.join(abi.zygisk_library_name());
            if !entry_exists(&path)? {
                continue;
            }
            let mut file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(path)
                .map_err(|e| e.to_string())?;
            let metadata = file.metadata().map_err(|e| e.to_string())?;
            if !metadata.is_file() {
                return Err("invalid Zygisk library artifact".into());
            }
            let mut header = [0; 20];
            file.read_exact(&mut header).map_err(|e| e.to_string())?;
            vpnhide_artifact_model::elf::shared_object_header(&header, metadata.len(), abi)
                .map_err(|e| e.to_string())?;
            found = true;
        }
        if !found {
            return Err("Zygisk module has no supported library artifact".into());
        }
        Ok(recipient)
    }

    pub fn is_bundled(&self) -> Result<bool, String> {
        Ok(matches!(
            self.verify()?,
            Recipient::Authorized | Recipient::Managed
        ))
    }

    pub(crate) fn is_managed(&self) -> Result<bool, String> {
        Ok(self.verify()? == Recipient::Managed)
    }

    pub fn read_authorized(
        &self,
        boot: &str,
    ) -> Result<Option<vpnhide_protocol::zygisk_activation::Authorization>, String> {
        if !self.is_bundled()? {
            return Err("not a bundled recipient".into());
        }
        self.read_grant(boot)
    }

    fn read_grant(
        &self,
        boot: &str,
    ) -> Result<Option<vpnhide_protocol::zygisk_activation::Authorization>, String> {
        use vpnhide_protocol::zygisk_activation::{Authorization, FILE_NAME, MAX_BYTES};
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.pinned_path().join(FILE_NAME))
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("authorization is not regular".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        Authorization::decode(&bytes, boot)
            .map(Some)
            .ok_or_else(|| "invalid or stale authorization".into())
    }

    /// Current or expired policy can be replaced only in the same directory
    /// and only if the durable writer owns its exact generation and bytes.
    pub(crate) fn prior_authority(
        &self,
        journal: &crate::journal::Journal,
    ) -> Result<Option<crate::journal::ZygiskAuthorityRecord>, String> {
        if self.authorization_absent()? {
            return Ok(None);
        }
        journal
            .retained_zygisk_authorities()
            .find(|record| {
                record.intent.zygisk_module.as_deref() == Some(self.path.as_path())
                    && self.require_authorization(record).is_ok()
            })
            .cloned()
            .map(Some)
            .ok_or_else(|| "Zygisk authorization has no retained exact owner".into())
    }

    pub(crate) fn authorization_absent(&self) -> Result<bool, String> {
        self.verify()?;
        let absent = !entry_exists(
            &self
                .pinned_path()
                .join(vpnhide_protocol::zygisk_activation::FILE_NAME),
        )?;
        self.verify()?;
        Ok(absent)
    }

    /// Absence is valid for idempotent revocation. This must not be used as
    /// proof that publication or policy delivery succeeded.
    pub(crate) fn check_authorization(
        &self,
        expected: &crate::journal::ZygiskAuthorityRecord,
    ) -> Result<(), String> {
        self.matching_authorization(expected).map(|_| ())
    }
    pub(crate) fn require_authorization(
        &self,
        expected: &crate::journal::ZygiskAuthorityRecord,
    ) -> Result<(), String> {
        self.matching_authorization(expected)?
            .ok_or("authorization is absent")?;
        Ok(())
    }
    fn matching_authorization(
        &self,
        expected: &crate::journal::ZygiskAuthorityRecord,
    ) -> Result<Option<vpnhide_protocol::zygisk_activation::Authorization>, String> {
        let reference = expected
            .reference()
            .ok_or("invalid authorization reference")?;
        let identity = (reference.directory_device, reference.directory_inode);
        if self.revalidate_identity()? != identity {
            return Err("authorization directory replaced".into());
        }
        let actual = self.read_authorized(&reference.boot_id)?;
        if actual.as_ref().is_some_and(|actual| {
            actual.generation != reference.generation || actual.wire != expected.intent.wire
        }) {
            return Err("different authorization generation or policy".into());
        }
        if self.revalidate_identity()? != identity {
            return Err("authorization directory replaced during readback".into());
        }
        Ok(actual)
    }

    pub(crate) fn revoke_expected(
        &self,
        expected: &crate::journal::ZygiskAuthorityRecord,
    ) -> Result<(), PublishError> {
        self.check_authorization(expected)
            .map_err(PublishError::BeforeWrite)?;
        self.revoke_authorization()?;
        self.check_authorization(expected)
            .map_err(PublishError::Unknown)?;
        let boot = &expected
            .intent
            .zygisk_authorization
            .as_ref()
            .expect("validated reference")
            .boot_id;
        if self
            .read_authorized(boot)
            .map_err(PublishError::Unknown)?
            .is_some()
        {
            return Err(PublishError::Unknown(
                "authorization remains present after revocation".into(),
            ));
        }
        Ok(())
    }

    /// Revoke future process authorization only. Existing hooks are not unloaded.
    /// Caller must durably journal the pinned recipient before this effect.
    pub fn revoke_authorization(&self) -> Result<(), PublishError> {
        let preflight = || -> Result<PathBuf, String> {
            if !self.is_bundled()? {
                return Err("not a bundled recipient".into());
            }
            let path = self
                .pinned_path()
                .join(vpnhide_protocol::zygisk_activation::FILE_NAME);
            if entry_exists(&path)?
                && !fs::symlink_metadata(&path)
                    .map_err(|e| e.to_string())?
                    .is_file()
            {
                return Err("authorization destination is not regular".into());
            }
            Ok(path)
        };
        let path = preflight().map_err(PublishError::BeforeWrite)?;
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(PublishError::Unknown(e.to_string())),
        }
        self.directory
            .sync_all()
            .map_err(|e| PublishError::Unknown(e.to_string()))
    }

    pub fn publish(&self, wire: &str) -> Result<(), PublishError> {
        self.publish_impl(wire, None)
    }

    /// Caller must journal this exact boot/generation/wire tuple before publication.
    /// Publication only authorizes future processes; it cannot remove existing hooks.
    pub fn publish_authorized(
        &self,
        authorization: &vpnhide_protocol::zygisk_activation::Authorization,
    ) -> Result<(), PublishError> {
        self.publish_impl(&authorization.wire, Some(authorization))
    }

    fn publish_impl(
        &self,
        wire: &str,
        authorization: Option<&vpnhide_protocol::zygisk_activation::Authorization>,
    ) -> Result<(), PublishError> {
        if matches!(self.access, Access::Revoke) {
            return Err(PublishError::BeforeWrite(
                "revocation-only recipient cannot publish authorization".into(),
            ));
        }
        if let Access::Withdrawing { boot, .. } = &self.access
            && authorization.is_none_or(|a| a.boot_id != *boot)
        {
            return Err(PublishError::BeforeWrite(
                "cannot change the boot of a withdrawing recipient".into(),
            ));
        }
        let encoded = authorization
            .map(|auth| {
                auth.encode()
                    .ok_or_else(|| PublishError::BeforeWrite("invalid Zygisk authorization".into()))
            })
            .transpose()?;
        let preflight = || -> Result<PathBuf, String> {
            vpnhide_activator::validate_zygisk_config_wire(wire).map_err(|e| e.to_string())?;
            let recipient = self.verify()?;
            if (matches!(recipient, Recipient::Authorized | Recipient::Managed))
                != authorization.is_some()
            {
                return Err("recipient requires its exact activation contract".into());
            }
            let filename = if authorization.is_some() {
                vpnhide_protocol::zygisk_activation::FILE_NAME
            } else {
                "targets.txt"
            };
            let path = self.pinned_path().join(filename);
            if entry_exists(&path)?
                && !fs::symlink_metadata(&path)
                    .map_err(|e| e.to_string())?
                    .file_type()
                    .is_file()
            {
                return Err("Zygisk policy destination is not a regular file".into());
            }
            // The shared atomic writer uses this per-process staging name. A
            // pre-existing symlink must never redirect its privileged write.
            let temp = path.with_extension(format!("tmp.{}", std::process::id()));
            if entry_exists(&temp)? {
                let metadata = fs::symlink_metadata(temp).map_err(|e| e.to_string())?;
                if !metadata.file_type().is_file() || metadata.nlink() != 1 {
                    return Err(
                        "Zygisk policy staging destination is not a private regular file".into(),
                    );
                }
            }
            Ok(path)
        };
        let path = preflight().map_err(PublishError::BeforeWrite)?;
        vpnhide_activator::write_atomic(&path, encoded.as_deref().unwrap_or(wire).as_bytes(), 0o644)
            .and_then(|()| Ok(self.directory.sync_all()?))
            .map_err(|e| PublishError::Unknown(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) use tests::fixture as test_fixture;
#[cfg(test)]
pub(crate) use tests::library as test_library;

/// Read back publication for future processes. This cannot establish hook health.
pub(crate) fn publication(
    record: &crate::journal::ZygiskAuthorityRecord,
    epoch: u64,
) -> Option<vpnhide_core_rpc::ZygiskLifecycle> {
    use vpnhide_core_rpc::ZygiskPublication as P;
    let expected = record.reference()?;
    let mut result = vpnhide_core_rpc::ZygiskLifecycle::pending(expected.clone(), epoch);
    let mut time: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut time) } == 0 && time.tv_sec >= 0 {
        result.observed_at_boot_ms =
            Some((time.tv_sec as u64).saturating_mul(1000) + (time.tv_nsec as u64) / 1_000_000);
    }
    let boot = crate::native_boot::read_boot_id(Path::new(crate::native_boot::BOOT_ID_PATH));
    if boot != expected.boot_id {
        result.publication = P::PriorBoot;
        return Some(result);
    }
    let module = record.intent.zygisk_module.as_ref()?;
    result.publication = (|| {
        let target = crate::zygisk::ZygiskTarget::for_revocation(module).ok()?;
        if target.identity().ok()? != (expected.directory_device, expected.directory_inode) {
            return None;
        }
        match target.read_authorized(&boot).ok()? {
            None => Some(P::Absent),
            Some(a) if a.matches(expected.generation, &record.intent.wire) => Some(P::Matching),
            Some(_) => Some(P::Different),
        }
    })()
    .unwrap_or(P::Unknown);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    const OLD: &str = "previous policy";
    const WIRE: &str = "vpnhide 2 config\ndebug 0\ndefault 0\nend 0\n";

    pub(crate) fn library(path: &Path, class: u8, machine: u16) {
        let mut bytes = vec![0; if class == 1 { 52 } else { 64 }];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes[4] = class;
        bytes[5] = 1;
        bytes[6] = 1;
        bytes[16..18].copy_from_slice(&3u16.to_le_bytes());
        bytes[18..20].copy_from_slice(&machine.to_le_bytes());
        fs::write(path, bytes).unwrap();
    }

    pub(crate) fn fixture(path: &Path) {
        fs::create_dir_all(path.join("zygisk")).unwrap();
        fs::write(
            path.join("module.prop"),
            include_str!("../../../zygisk/module/module.prop"),
        )
        .unwrap();
        library(&path.join("zygisk/arm64-v8a.so"), 2, 183);
        fs::write(path.join("targets.txt"), OLD).unwrap();
    }

    #[test]
    fn publication_readback_requires_presence_while_revocation_accepts_absence() {
        let root = tempfile::tempdir().unwrap();
        fixture(root.path());
        fs::write(
            root.path().join("module.prop"),
            "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
        )
        .unwrap();
        let target = ZygiskTarget::open(root.path()).unwrap();
        let boot = "12345678-1234-1234-1234-123456789abc";
        let expected = crate::journal::ZygiskAuthorityRecord {
            operation: vpnhide_core_rpc::OperationId(42),
            intent: crate::journal::NativeIntent {
                backend: vpnhide_core_rpc::NativeBackend::Zygisk,
                wire: WIRE.into(),
                zygisk_module: Some(root.path().into()),
                zygisk_authorization: Some(crate::journal::ZygiskAuthorizationIntent {
                    boot_id: boot.into(),
                    generation: 42,
                    directory_identity: target.identity().unwrap(),
                }),
            },
        };
        target.check_authorization(&expected).unwrap();
        assert!(target.require_authorization(&expected).is_err());
        target
            .publish_authorized(&vpnhide_protocol::zygisk_activation::Authorization {
                boot_id: boot.into(),
                generation: 42,
                wire: WIRE.into(),
            })
            .unwrap();
        target.require_authorization(&expected).unwrap();
        target
            .publish_authorized(&vpnhide_protocol::zygisk_activation::Authorization {
                boot_id: boot.into(),
                generation: 43,
                wire: WIRE.into(),
            })
            .unwrap();
        assert!(target.require_authorization(&expected).is_err());
        assert!(target.check_authorization(&expected).is_err());
        target.revoke_authorization().unwrap();
        assert!(target.require_authorization(&expected).is_err());
        target.check_authorization(&expected).unwrap();
    }
    #[test]
    fn revocation_removes_future_authority_not_an_already_consumed_generation() {
        use vpnhide_protocol::zygisk_activation::{Authorization, FILE_NAME};
        let root = tempfile::tempdir().unwrap();
        fixture(root.path());
        fs::write(
            root.path().join("module.prop"),
            "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
        )
        .unwrap();
        let target = ZygiskTarget::open(root.path()).unwrap();
        let boot = "12345678-1234-1234-1234-123456789abc";
        let authorization = Authorization {
            boot_id: boot.into(),
            generation: 42,
            wire: WIRE.into(),
        };
        target.publish_authorized(&authorization).unwrap();
        let mut already_open = File::open(root.path().join(FILE_NAME)).unwrap();
        target.revoke_authorization().unwrap();
        assert!(target.read_authorized(boot).unwrap().is_none());
        let mut prior = Vec::new();
        already_open.read_to_end(&mut prior).unwrap();
        assert_eq!(Authorization::decode(&prior, boot).unwrap(), authorization);
        target.revoke_authorization().unwrap(); // explicit repeated removal is idempotent
        symlink(root.path().join("targets.txt"), root.path().join(FILE_NAME)).unwrap();
        assert!(matches!(
            target.revoke_authorization(),
            Err(PublishError::BeforeWrite(_))
        ));
        assert_eq!(
            fs::read_to_string(root.path().join("targets.txt")).unwrap(),
            OLD
        );
    }

    #[test]
    fn bundled_recipient_requires_explicit_boot_generation_and_exact_wire() {
        use vpnhide_protocol::zygisk_activation::{Authorization, FILE_NAME};
        let root = tempfile::tempdir().unwrap();
        fixture(root.path());
        let boot = "12345678-1234-1234-1234-123456789abc";
        let authorization = Authorization {
            boot_id: boot.into(),
            generation: 10,
            wire: WIRE.into(),
        };
        let legacy = ZygiskTarget::open(root.path()).unwrap();
        assert!(matches!(
            legacy.publish_authorized(&authorization),
            Err(PublishError::BeforeWrite(_))
        ));
        fs::write(
            root.path().join("module.prop"),
            "id=vpnhide_core\nvpnhideControl=2\nvpnhideActivation=1\n",
        )
        .unwrap();
        let target = ZygiskTarget::open(root.path()).unwrap();
        assert!(matches!(
            target.publish(WIRE),
            Err(PublishError::BeforeWrite(_))
        ));
        assert!(!root.path().join(FILE_NAME).exists());
        target.publish_authorized(&authorization).unwrap();
        let bytes = fs::read(root.path().join(FILE_NAME)).unwrap();
        let parsed = Authorization::decode(&bytes, boot).unwrap();
        assert!(parsed.matches(10, WIRE));
        assert!(!parsed.matches(9, WIRE));
        assert_eq!(
            fs::read_to_string(root.path().join("targets.txt")).unwrap(),
            OLD
        );
        let mut replacement = authorization;
        replacement.generation = 11;
        replacement.wire = WIRE.replace("debug 0", "debug 1");
        target.publish_authorized(&replacement).unwrap();
        assert_eq!(
            Authorization::decode(&fs::read(root.path().join(FILE_NAME)).unwrap(), boot).unwrap(),
            replacement
        );
        assert!(
            !Authorization::decode(&bytes, boot)
                .unwrap()
                .matches(11, &replacement.wire)
        );
    }

    #[test]
    fn publishes_atomically_for_supported_abis_without_claiming_injection() {
        for abi in ["64", "32", "both"] {
            let dir = tempfile::tempdir().unwrap();
            fixture(dir.path());
            if abi != "64" {
                library(&dir.path().join("zygisk/armeabi-v7a.so"), 1, 40);
            }
            if abi == "32" {
                fs::remove_file(dir.path().join("zygisk/arm64-v8a.so")).unwrap();
            }
            let mut old_reader = File::open(dir.path().join("targets.txt")).unwrap();
            ZygiskTarget::open(dir.path())
                .unwrap()
                .publish(WIRE)
                .unwrap();
            let mut text = String::new();
            old_reader.read_to_string(&mut text).unwrap();
            assert_eq!(text, OLD, "existing reader retains its whole old snapshot");
            assert_eq!(
                fs::read_to_string(dir.path().join("targets.txt")).unwrap(),
                WIRE
            );
            assert_eq!(
                fs::metadata(dir.path().join("targets.txt"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
        }
    }

    #[test]
    fn rejects_foreign_incompatible_or_ambiguous_manifest_without_writing() {
        for profile in [
            "id=other\nvpnhideControl=2\n",
            "id=vpnhide_zygisk\n",
            "id=vpnhide_zygisk\nvpnhideControl=3\n",
            "id=vpnhide_zygisk\nvpnhideControl=2\nvpnhideControl=2\n",
        ] {
            let dir = tempfile::tempdir().unwrap();
            fixture(dir.path());
            fs::write(dir.path().join("module.prop"), profile).unwrap();
            assert!(ZygiskTarget::open(dir.path()).is_err());
            assert_eq!(
                fs::read_to_string(dir.path().join("targets.txt")).unwrap(),
                OLD
            );
        }
    }

    #[test]
    fn verifies_artifact_architecture_and_manifest_file_type() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        library(&dir.path().join("zygisk/arm64-v8a.so"), 1, 40);
        assert!(ZygiskTarget::open(dir.path()).is_err());
        library(&dir.path().join("zygisk/arm64-v8a.so"), 2, 183);
        fs::rename(
            dir.path().join("module.prop"),
            dir.path().join("other.prop"),
        )
        .unwrap();
        symlink("other.prop", dir.path().join("module.prop")).unwrap();
        assert!(ZygiskTarget::open(dir.path()).is_err());
    }

    #[test]
    fn rechecks_disable_removal_and_protocol_after_selection() {
        for change in ["disable", "remove", "protocol", "library"] {
            let dir = tempfile::tempdir().unwrap();
            fixture(dir.path());
            let target = ZygiskTarget::open(dir.path()).unwrap();
            match change {
                "protocol" => fs::write(dir.path().join("module.prop"), "id=foreign\n").unwrap(),
                "library" => fs::remove_file(dir.path().join("zygisk/arm64-v8a.so")).unwrap(),
                marker => fs::write(dir.path().join(marker), "").unwrap(),
            }
            assert!(matches!(
                target.publish(WIRE),
                Err(PublishError::BeforeWrite(_))
            ));
            assert_eq!(
                fs::read_to_string(dir.path().join("targets.txt")).unwrap(),
                OLD
            );
        }
    }

    #[test]
    fn refuses_replaced_module_directory() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("module");
        fixture(&module);
        let target = ZygiskTarget::open(&module).unwrap();
        let moved = dir.path().join("moved");
        fs::rename(&module, &moved).unwrap();
        fixture(&module);
        assert!(matches!(
            target.publish(WIRE),
            Err(PublishError::BeforeWrite(_))
        ));
        for path in [&module, &moved] {
            assert_eq!(fs::read_to_string(path.join("targets.txt")).unwrap(), OLD);
        }
    }

    #[test]
    fn refuses_redirected_destinations_and_staging_hardlinks() {
        for redirected in ["destination", "staging", "hardlink"] {
            let dir = tempfile::tempdir().unwrap();
            fixture(dir.path());
            let outside = dir.path().join("outside");
            fs::write(&outside, "untouched").unwrap();
            let destination = if redirected == "destination" {
                dir.path().join("targets.txt")
            } else {
                dir.path()
                    .join(format!("targets.tmp.{}", std::process::id()))
            };
            let _ = fs::remove_file(&destination);
            if redirected == "hardlink" {
                fs::hard_link(&outside, &destination).unwrap();
            } else {
                symlink(&outside, &destination).unwrap();
            }
            let target = ZygiskTarget::open(dir.path()).unwrap();
            assert!(matches!(
                target.publish(WIRE),
                Err(PublishError::BeforeWrite(_))
            ));
            assert_eq!(fs::read_to_string(outside).unwrap(), "untouched");
        }
    }

    #[test]
    fn rejects_invalid_or_whitelist_payload_before_publication() {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path());
        let target = ZygiskTarget::open(dir.path()).unwrap();
        for wire in [
            "invalid",
            "vpnhide 2 config\ndebug 0\ndefault 40000\nend 0\n",
        ] {
            assert!(matches!(
                target.publish(wire),
                Err(PublishError::BeforeWrite(_))
            ));
            assert_eq!(
                fs::read_to_string(dir.path().join("targets.txt")).unwrap(),
                OLD
            );
        }
    }
}
