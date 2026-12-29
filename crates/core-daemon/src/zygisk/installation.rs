//! Resolve the installed recipient of the boot policy. This is independent
//! of whether a provider ever starts an app process or installs any hooks.
use super::{ZygiskTarget, open_directory};
use crate::maintenance::zygisk_projection::{self, work::ActiveProjectionReadback};
use crate::native_boot::prepared::ZygiskRecipientBinding;
use crate::payloads::Catalog;
use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use vpnhide_protocol::zygisk_activation::MANAGED_MODULE_ID;

#[derive(Debug, Default)]
pub(crate) struct Installation(Mutex<Option<Scope>>);

#[derive(Debug)]
struct Scope {
    root: PathBuf,
    boot_id: String,
    epoch: u64,
    recipient: Recipient,
}

#[derive(Debug)]
enum Recipient {
    Bundled,
    // During exit the provider can still serve this boot's copy. Only keep
    // the existing recipient while its original authorization is intact.
    Withdrawing((u64, u64)),
    // Compatibility with earlier two-entry installs. Keep both directory
    // leases from manager readback until the boot binding is discarded.
    Managed(Box<ActiveProjectionReadback>),
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn identity(file: &File, uid: u32) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err(invalid("invalid Zygisk installation directory"));
    }
    Ok((meta.dev(), meta.ino()))
}

fn require_lease(path: &Path, lease: &File, expected: (u64, u64), uid: u32) -> io::Result<()> {
    if identity(lease, uid)? != expected || identity(&open_directory(path)?, uid)? != expected {
        return Err(invalid("Zygisk installation directory changed"));
    }
    Ok(())
}

impl Scope {
    fn managed_path(&self) -> io::Result<PathBuf> {
        Ok(self
            .root
            .parent()
            .ok_or_else(|| invalid("invalid Core directory"))?
            .join(MANAGED_MODULE_ID))
    }
    fn target(&self, path: &Path) -> Result<ZygiskTarget, String> {
        if path == self.root
            && let Recipient::Withdrawing(owner) = self.recipient
        {
            return ZygiskTarget::withdrawing(&self.root, owner, &self.boot_id);
        }
        ZygiskTarget::open(path)
    }
}

impl Installation {
    pub(crate) fn configure(&self, root: PathBuf, boot_id: String, epoch: u64) {
        *self.0.lock().expect("Zygisk installation") = Some(Scope {
            root,
            boot_id,
            epoch,
            recipient: Recipient::Bundled,
        });
    }

    pub(crate) fn target(&self, path: &Path) -> Result<ZygiskTarget, String> {
        match self.0.lock().expect("Zygisk installation").as_ref() {
            Some(scope) => scope.target(path),
            None => ZygiskTarget::open(path),
        }
    }

    /// The provider can still specialize new processes from its cached image
    /// after withdrawal. Only an explicit exit from this boot's actual owner
    /// may use that path. A missing library directory alone grants nothing.
    pub(crate) fn retain_withdrawing_owner(&self, journal: &crate::journal::Journal) {
        let mut lock = self.0.lock().expect("Zygisk installation");
        let Some(context) = lock.as_mut() else { return };
        if !matches!(context.recipient, Recipient::Bundled) || journal.has_unknown() {
            return;
        }
        let Some(choice) = &journal.backend_choice else {
            return;
        };
        let Some(grant) = &journal.zygisk_authority else {
            return;
        };
        let Some(reference) = grant.reference() else {
            return;
        };
        if choice.requested_in_boot != context.boot_id
            || choice.request.choice.preference() == vpnhide_core_rpc::BackendPreference::Zygisk
            || reference.boot_id != context.boot_id
            || grant.intent.zygisk_module.as_ref() != Some(&context.root)
            || !journal.native_startup.as_ref().is_some_and(|attempt| {
                attempt.boot_id == context.boot_id
                    && attempt
                        .completed
                        .as_ref()
                        .and_then(|r| r.selection)
                        .is_some_and(|s| s.backend == vpnhide_core_rpc::NativeBackend::Zygisk)
            })
        {
            return;
        }
        let owner = (reference.directory_device, reference.directory_inode);
        if crate::zygisk::ZygiskTarget::withdrawing(&context.root, owner, &context.boot_id)
            .and_then(|target| target.require_authorization(grant))
            .is_ok()
        {
            context.recipient = Recipient::Withdrawing(owner);
        }
    }

    pub(crate) fn bind_projection_owned(
        &self,
        source: &Path,
        recipient: &Path,
        readback: &ActiveProjectionReadback,
        uid: u32,
        boot: &str,
        epoch: u64,
    ) -> io::Result<()> {
        let mut state = self.0.lock().expect("Zygisk installation");
        let current = state
            .as_mut()
            .ok_or_else(|| invalid("Zygisk installation missing"))?;
        if current.root != source
            || current.managed_path()? != recipient
            || current.boot_id != boot
            || current.epoch != epoch
        {
            return Err(invalid(
                "projection is outside the active Core installation",
            ));
        }
        let image = &readback.image;
        image.descriptor.validate()?;
        if !image.valid_for(&image.descriptor)
            || !readback
                .source
                .valid_source(&image.descriptor.manifest_file_sha256)
        {
            return Err(invalid("managed projection readback incomplete"));
        }
        require_lease(
            source,
            &readback.source_directory,
            readback.source.root,
            uid,
        )?;
        require_lease(
            recipient,
            &readback.recipient_directory,
            image.directory,
            uid,
        )?;
        let target = ZygiskTarget::open(recipient).map_err(io::Error::other)?;
        if !target.is_managed().map_err(io::Error::other)? {
            return Err(invalid("projection recipient contract changed"));
        }
        current.recipient = Recipient::Managed(Box::new(readback.clone()));
        Ok(())
    }

    pub(crate) fn owns_projection(&self, modules: &Path) -> bool {
        let state = self.0.lock().expect("Zygisk installation");
        let Some(Scope {
            root,
            recipient: Recipient::Managed(active),
            ..
        }) = state.as_ref()
        else {
            return false;
        };
        let uid = unsafe { libc::geteuid() };
        root == &modules.join("vpnhide_core")
            && require_lease(root, &active.source_directory, active.source.root, uid).is_ok()
            && require_lease(
                &modules.join(MANAGED_MODULE_ID),
                &active.recipient_directory,
                active.image.directory,
                uid,
            )
            .is_ok()
    }

    /// A verified integrated installation needs no extra recipient record.
    /// The earlier split layout must still match its retained readback.
    pub(crate) fn verified_recipient(
        &self,
        catalog: &Catalog,
    ) -> io::Result<Option<ZygiskRecipientBinding>> {
        let state = self.0.lock().expect("Zygisk installation");
        let current = state
            .as_ref()
            .ok_or_else(|| invalid("Zygisk installation missing"))?;
        let uid = unsafe { libc::geteuid() };
        let root = open_directory(&current.root)?;
        if identity(&root, uid)? != catalog.root_identity {
            return Err(invalid("Core catalog directory changed"));
        }
        match &current.recipient {
            Recipient::Managed(active) => {
                let path = current.managed_path()?;
                let descriptor = &active.image.descriptor;
                if active.source.root != catalog.root_identity
                    || descriptor.source_commit != catalog.manifest.bundle_commit
                    || descriptor.manifest_file_sha256 != catalog.manifest_sha256
                    || descriptor.manifest_sha256
                        != crate::native_boot::prepared::manifest_digest(&catalog.manifest)
                {
                    return Err(invalid("managed source catalog changed"));
                }
                let image =
                    zygisk_projection::ProjectionImage::inspect_code_owned(&path, descriptor, uid)?;
                require_lease(
                    &path,
                    &active.recipient_directory,
                    active.image.directory,
                    uid,
                )?;
                require_lease(
                    &current.root,
                    &active.source_directory,
                    active.source.root,
                    uid,
                )?;
                if image.directory != active.image.directory {
                    return Err(invalid("managed recipient changed"));
                }
                Ok(Some(ZygiskRecipientBinding { path, image }))
            }
            Recipient::Bundled | Recipient::Withdrawing(_) => {
                let target = current.target(&current.root).map_err(io::Error::other)?;
                if matches!(current.recipient, Recipient::Bundled) {
                    zygisk_projection::bundled::verify_discovery(&root, catalog, uid)?;
                }
                if target.revalidate_identity().map_err(io::Error::other)? != catalog.root_identity
                {
                    return Err(invalid("Zygisk recipient changed during preparation"));
                }
                Ok(None)
            }
        }
    }
}
