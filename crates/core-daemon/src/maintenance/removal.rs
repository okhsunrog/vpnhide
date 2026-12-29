//! Only the running Core can request its own removal. No installer, global
//! manager command or user-supplied module name is involved.
use super::legacy_modules::{self, LegacyInventory};
use crate::payloads::open_beneath;
use std::{
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};
use vpnhide_core_rpc::RemovalResult as Outcome;
use vpnhide_protocol::zygisk_activation::{
    MANAGED_MODULE_ID, MAX_MODULE_PROP_BYTES, Recipient, recipient_from_manifest,
};

pub(crate) struct InstalledCore {
    directory: File,
    uid: u32,
}

fn exists(path: &Path) -> bool {
    !matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

fn identity(file: &File) -> io::Result<(u64, u64)> {
    file.metadata().map(|m| (m.dev(), m.ino()))
}

impl InstalledCore {
    pub(crate) fn capture(root: &Path, running: &File, uid: u32) -> Result<Self, Outcome> {
        let adb = root.join("data/adb");
        let modules = adb.join("modules");
        let active = modules.join("vpnhide_core");
        if exists(&adb.join("modules_update/vpnhide_core"))
            || exists(&active.join("update"))
            || exists(&active.join(".ksu_hot_install"))
        {
            return Err(Outcome::PendingUpdate);
        }
        if LegacyInventory::present(&modules)
            || LegacyInventory::present(&adb.join("modules_update"))
            || exists(&modules.join(MANAGED_MODULE_ID))
            || exists(&adb.join("modules_update").join(MANAGED_MODULE_ID))
        {
            return Err(Outcome::LegacyModules);
        }
        let verify = || -> io::Result<Self> {
            // Managers may use mode 0777 on modules inside private /data/adb.
            // Pin the exact recipient, without relaxing the installer's checks.
            let parent = legacy_modules::directory(&adb, uid)?;
            let data = adb.join("vpnhide").symlink_metadata()?;
            // Older boots could create this intermediate directory with umask
            // 000. Only accept that layout beneath an owner-only /data/adb.
            if !data.is_dir()
                || data.uid() != uid
                || (data.mode() & 0o022 != 0 && parent.metadata()?.mode() & 0o077 != 0)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            legacy_modules::directory(&adb.join("vpnhide/core"), uid)?;
            let directory = legacy_modules::directory(&active, uid)?;
            if exists(&active.join("remove")) {
                legacy_modules::check_marker(&directory, c"remove", uid)?;
            }
            for dir in crate::effects::RESET_DIRS
                .iter()
                .chain(crate::effects::LEGACY_ORPHAN_DIRS)
            {
                let dir = root.join(dir.trim_start_matches('/'));
                if exists(&dir) && !dir.symlink_metadata()?.is_dir() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
            }
            let exe = open_beneath(&directory, "vpnhide-core")?;
            let m = exe.metadata()?;
            let mut prop = Vec::new();
            open_beneath(&directory, "module.prop")?
                .take(MAX_MODULE_PROP_BYTES as u64 + 1)
                .read_to_end(&mut prop)?;
            if !modules.symlink_metadata()?.is_dir()
                || !m.is_file()
                || m.uid() != uid
                || m.mode() & 0o022 != 0
                || identity(&exe)? != identity(running)?
                || recipient_from_manifest(&prop) != Some(Recipient::Authorized)
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            Ok(Self { directory, uid })
        };
        verify().map_err(|_| Outcome::UnverifiedInstall)
    }

    pub(crate) fn schedule(&self, root: &Path, running: &File) -> io::Result<()> {
        let current =
            Self::capture(root, running, self.uid).map_err(|_| io::ErrorKind::InvalidData)?;
        if identity(&current.directory)? != identity(&self.directory)?
            || exists(
                &root
                    .join("data/adb/modules/vpnhide_core")
                    .join(vpnhide_protocol::zygisk_activation::FILE_NAME),
            )
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        legacy_modules::mark(&self.directory, c"remove", self.uid)?;
        self.directory.sync_all()
    }
}
