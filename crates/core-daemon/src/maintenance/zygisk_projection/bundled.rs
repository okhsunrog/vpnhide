//! The public ZIP is passive. Core publishes or withdraws the whole ABI set
//! with one rename. The choice writer and install handoff use the same code.
use super::*;
use crate::maintenance::legacy_modules::LegacyInventory;
use crate::payloads::{Abi, PayloadKind};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use vpnhide_artifact_model::core_layout::ZYGISK_UNLOADED;
use vpnhide_core_rpc::{BackendChoiceRequest, BackendPreference, PhaseOutcome};

const TEMP: &str = ".vpnhide-zygisk";
const LIVE: &str = "zygisk";

fn pinned(dir: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
}

fn owned(dir: &File, uid: u32) -> io::Result<()> {
    let meta = dir.metadata()?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o022 != 0 {
        return Err(invalid());
    }
    Ok(())
}

fn require_recipient(root: &File, uid: u32) -> io::Result<()> {
    owned(root, uid)?;
    let (prop, _) = bytes(
        root,
        "module.prop",
        vpnhide_protocol::zygisk_activation::MAX_MODULE_PROP_BYTES as u64,
        uid,
        Instant::now() + BUDGET,
    )?;
    if recipient_from_manifest(&prop) != Some(Recipient::Authorized) {
        return Err(invalid());
    }
    for name in ["disable", "remove", ".ksu_hot_install"] {
        absent(&pinned(root).join(name))?;
    }
    Ok(())
}

fn names() -> BTreeSet<String> {
    [Abi::Arm64, Abi::Arm32]
        .into_iter()
        .map(|abi| abi.zygisk_library_name().to_owned())
        .collect()
}

// Validate the entire discovery directory, including unexpected or redirected
// entries. Checking the two expected hashes alone would miss an extra ABI.
fn check_directory(dir: &File, uid: u32) -> io::Result<()> {
    owned(dir, uid)?;
    let mut files = names();
    files.insert(ZYGISK_UNLOADED.into());
    require_layout(dir, &files, &files, uid, Instant::now() + BUDGET)
}

/// The installer publishes ordinary copies. Compare both with the same
/// verified catalog used for selection, independently of the provider's
/// choice of backing file in a future app process.
pub(crate) fn verify_discovery(root: &File, catalog: &Catalog, uid: u32) -> io::Result<()> {
    require_recipient(root, uid)?;
    if identity(root)? != catalog.root_identity {
        return Err(invalid());
    }
    let live = directory(&pinned(root).join(LIVE))?;
    check_directory(&live, uid)?;
    let deadline = Instant::now() + BUDGET;
    for abi in [Abi::Arm64, Abi::Arm32] {
        let expected = catalog
            .manifest
            .payloads
            .iter()
            .find(|p| p.implementation == PayloadKind::Zygisk { abi })
            .ok_or_else(invalid)?;
        let file = open_beneath(&live, abi.zygisk_library_name())?;
        let actual = read_file(&file, uid, expected.bytes, deadline)?.identity;
        if actual.sha256 != expected.sha256 || actual.bytes != expected.bytes {
            return Err(invalid());
        }
    }
    Ok(())
}

fn cleanup(root: &File, uid: u32) -> io::Result<()> {
    let path = pinned(root).join(TEMP);
    let temp = match directory(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    check_directory(&temp, uid)?;
    for name in names().into_iter().chain([ZYGISK_UNLOADED.to_owned()]) {
        match fs::remove_file(pinned(&temp).join(name)) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    fs::remove_dir(path)?;
    root.sync_all()
}

fn prepare_files(root: &File, uid: u32) -> io::Result<()> {
    let catalog = Catalog::open_pinned_before(root, Some(Instant::now() + BUDGET))?;
    catalog.manifest.require_complete()?;
    let scratch = pinned(root).join(TEMP);
    fs::DirBuilder::new().mode(0o700).create(&scratch)?;
    let temp = directory(&scratch)?;
    owned(&temp, uid)?;
    for payload in catalog.payloads {
        let PayloadKind::Zygisk { abi } = payload.metadata.implementation else {
            continue;
        };
        let name = abi.zygisk_library_name();
        let mut out = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o644)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(pinned(&temp).join(name))?;
        io::copy(&mut payload.file.take(payload.metadata.bytes + 1), &mut out)?;
        out.set_permissions(fs::Permissions::from_mode(0o644))?;
        out.sync_all()?;
        let check = read_file(&out, uid, payload.metadata.bytes, Instant::now() + BUDGET)?;
        if check.identity.sha256 != payload.metadata.sha256
            || check.identity.bytes != payload.metadata.bytes
        {
            return Err(invalid());
        }
        let mut header = [0; 20];
        std::os::unix::fs::FileExt::read_exact_at(&out, &mut header, 0)?;
        vpnhide_artifact_model::elf::shared_object_header(&header, payload.metadata.bytes, abi)?;
    }
    temp.set_permissions(fs::Permissions::from_mode(0o755))?;
    temp.sync_all()?;
    check_directory(&temp, uid)
}

fn change(
    root: &File,
    uid: u32,
    enable: bool,
    check: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    require_recipient(root, uid)?;
    absent(&pinned(root).join(TEMP))?;
    let (from, to) = if enable {
        absent(&pinned(root).join(LIVE))?;
        prepare_files(root, uid)?;
        (TEMP, LIVE)
    } else {
        check_directory(&directory(&pinned(root).join(LIVE))?, uid)?;
        (LIVE, TEMP)
    };
    check()?;
    super::super::rename_no_replace(root, from, root, to)?;
    root.sync_all()?;
    Ok(())
}

/// Stored only in the in-flight StageBackendChoice. A crash may land the
/// directory rename without landing its receipt. Resolve that by observing the
/// original installation, never by replaying a package-manager command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingSwitch {
    pub(crate) boot_id: String,
    before: ImageFence,
    legacy: LegacyInventory,
}

pub(crate) struct PreparedSwitch {
    pub pending: PendingSwitch,
    paths: ProjectionPaths,
    directory: File,
    running: File,
    uid: u32,
    enable: bool,
    _legacy: Option<legacy::PreparedLegacyAdoption>,
}

impl PreparedSwitch {
    pub fn prepare(paths: ProjectionPaths, enable: bool) -> io::Result<Self> {
        Self::prepare_owned(paths, enable, File::open("/proc/self/exe")?, 0)
    }
    pub(crate) fn prepare_owned(
        paths: ProjectionPaths,
        enable: bool,
        running: File,
        uid: u32,
    ) -> io::Result<Self> {
        let dir = directory(&paths.source())?;
        let before = ImageFence::inspect(&paths.source(), None, Abi::Arm64, uid)?;
        let adoption =
            legacy::PreparedLegacyAdoption::capture_for(&paths.root, uid, |inventory| {
                inventory.standalone().is_some()
            })?;
        if before.published() && (enable || adoption.is_some()) {
            return Err(invalid());
        }
        absent(&pinned(&dir).join(TEMP))?;
        if before.published() {
            check_directory(&directory(&pinned(&dir).join(LIVE))?, uid)?;
        } else if !enable && adoption.is_none() {
            return Err(invalid());
        }
        let pending = PendingSwitch {
            boot_id: paths.boot()?,
            before,
            legacy: adoption
                .as_ref()
                .map(|p| p.inventory.clone())
                .unwrap_or(LegacyInventory { modules: vec![] }),
        };
        let prepared = Self {
            pending,
            paths,
            directory: dir,
            running,
            uid,
            enable,
            _legacy: adoption,
        };
        prepared.require_fresh()?;
        Ok(prepared)
    }
    pub fn legacy_context(&self) -> Option<(&Path, &LegacyInventory)> {
        self._legacy
            .as_ref()
            .map(|l| (self.paths.root.as_path(), &l.inventory))
    }
    pub fn withdrawing(&self) -> bool {
        self.pending.before.published()
    }
    pub fn require_fresh(&self) -> io::Result<()> {
        let p = &self.paths;
        require_recipient(&self.directory, self.uid)?;
        if p.boot()? != self.pending.boot_id
            || identity(&self.directory)? != self.pending.before.root
        {
            return Err(invalid());
        }
        absent(&p.source().join("update"))?;
        absent(&p.root.join("data/adb/modules_update/vpnhide_core"))?;
        absent(&p.active())?;
        absent(&p.staged())?;
        self.pending
            .legacy
            .require_unchanged_owned(&p.root, self.uid)?;
        self.pending
            .before
            .require_running_owned(&self.running, self.uid)?;
        self.pending
            .before
            .require_unchanged_owned(&p.source(), self.uid)
    }
    pub fn source(&self) -> PathBuf {
        self.paths.source()
    }
    pub fn apply(&self, journal: &mut crate::journal::Journal) -> io::Result<()> {
        // A kernel destination from a standalone install has no Core discovery
        // directory to withdraw. The durable choice authorizes retirement only.
        if (self.enable || self.withdrawing())
            && let Err(e) = change(&self.directory, self.uid, self.enable, || {
                self.require_fresh()
            })
        {
            crate::alog::info(&format!("Zygisk directory change failed: {e}"));
        }
        crate::recovery::maybe_crash_for_test("backend-choice-directory");
        crate::journal::backend_choice::reconcile_directory(
            journal,
            Some(&self.paths.root),
            self.uid,
        )
    }
}

impl PendingSwitch {
    pub(crate) fn valid(&self, request: &BackendChoiceRequest) -> bool {
        let publishing = request.choice.preference() == BackendPreference::Zygisk;
        let valid_change = if self.legacy.modules.is_empty() {
            self.before.published() != publishing
        } else {
            !self.before.published()
                && (self.legacy.standalone().is_some()
                    || (publishing && legacy::valid_inventory(&self.legacy)))
        };
        work::valid_boot(&self.boot_id)
            && valid_change
            && self
                .before
                .files
                .get("payloads/manifest.json")
                .is_some_and(|m| self.before.valid_source(&m.identity.sha256))
    }
    pub(crate) fn observe(
        &self,
        root: &Path,
        uid: u32,
        request: &BackendChoiceRequest,
    ) -> io::Result<PhaseOutcome> {
        if !self.valid(request) {
            return Err(invalid());
        }
        let path = root.join("data/adb/modules/vpnhide_core");
        let dir = directory(&path)?;
        require_recipient(&dir, uid)?;
        let after = ImageFence::inspect(&path, None, Abi::Arm64, uid)?;
        if !self.before.same_installation(&after) || identity(&dir)? != self.before.root {
            return Err(invalid());
        }
        if after.published() {
            check_directory(&directory(&pinned(&dir).join(LIVE))?, uid)?;
        }
        cleanup(&dir, uid)?;
        if after.published() != (request.choice.preference() == BackendPreference::Zygisk) {
            return if after == self.before {
                Ok(PhaseOutcome::FailedKnown)
            } else {
                Err(invalid())
            };
        }
        if after.published() == self.before.published() && after != self.before {
            return Err(invalid());
        }
        if !self.legacy.modules.is_empty() && !self.legacy.retirement_observed_owned(root, uid)? {
            self.legacy.retire_owned(root, uid)?;
            if !self.legacy.retirement_observed_owned(root, uid)? {
                return Err(invalid());
            }
        }
        after.require_unchanged_owned(&path, uid)?;
        dir.sync_all()?;
        Ok(PhaseOutcome::Confirmed)
    }
}

pub(crate) fn switch_pending(journal: &crate::journal::Journal) -> bool {
    journal.operations.iter().any(|e| {
        matches!(
            &e.command,
            Some(crate::journal::CommandIntent::StageBackendChoice {
                directory: Some(_),
                ..
            })
        )
    })
}

/// A provider, a config import or an old grant alone cannot opt into discovery.
pub(crate) fn selected(journal: &crate::journal::Journal) -> bool {
    journal.backend_choice.as_ref().is_some_and(|choice| {
        !choice.inherited
            && choice.valid(journal.issued_through)
            && choice.request.choice.preference() == BackendPreference::Zygisk
    }) && !journal
        .zygisk_projection
        .as_ref()
        .is_some_and(|work| work.retained())
        && !journal
            .zygisk_withdrawal
            .as_ref()
            .is_some_and(|work| work.retained())
}

pub(crate) fn pending_entry(journal: &crate::journal::Journal, boot: &str) -> bool {
    selected(journal)
        && journal
            .backend_choice
            .as_ref()
            .is_some_and(|c| c.requested_in_boot == boot)
}

// APatch creates the module's private directory before invoking customize.sh.
// Any content, including a marker, requires the full existing-image checks.
fn empty_install_dir(dir: &File, uid: u32) -> io::Result<bool> {
    let meta = dir.metadata()?;
    Ok(meta.uid() == uid
        && meta.mode() & 0o7777 == 0o700
        && fs::read_dir(pinned(dir))?.next().is_none())
}

/// Called by the incoming ZIP's customization step. Both the service and
/// discovery files belong to the same manager transaction. No prior libraries,
/// activation files, APK state or policies are copied across installations.
pub(super) fn stage_update(
    paths: &ProjectionPaths,
    incoming: &Path,
    running: &File,
    journal: &crate::journal::Journal,
    uid: u32,
) -> io::Result<()> {
    use super::super::image::Layout;
    if !selected(journal)
        || journal.has_unknown()
        || switch_pending(journal)
        || incoming != paths.root.join("data/adb/modules_update/vpnhide_core")
    {
        return Err(invalid());
    }
    let source = paths.source();
    let existing = match directory(&source) {
        Ok(old) => Some(old),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let before = match &existing {
        Some(old) if !empty_install_dir(old, uid)? => {
            require_recipient(old, uid)?;
            let image = ImageFence::inspect(&source, None, Abi::Arm64, uid)?;
            if !image.published() || image.root != identity(old)? {
                return Err(invalid());
            }
            check_directory(&directory(&pinned(old).join(LIVE))?, uid)?;
            Some(image)
        }
        _ => None,
    };
    let staged = directory(incoming)?;
    let passive = ImageFence::inspect_layout(incoming, None, Abi::Arm64, uid, Layout::Passive)?;
    passive.require_running_owned(running, uid)?;
    if passive.root != identity(&staged)? {
        return Err(invalid());
    }
    let recheck = || {
        absent(&paths.active())?;
        absent(&paths.staged())?;
        let current = crate::journal::read(&paths.persistent.join("operations.json"))?;
        if current.backend_choice != journal.backend_choice
            || !selected(&current)
            || current.has_unknown()
            || switch_pending(&current)
        {
            return Err(invalid());
        }
        if let Some(before) = &before {
            before.require_unchanged_owned(&source, uid)?;
        } else {
            // A manager uninstall can remove the previous installation without
            // erasing the user's explicit choice. Only the new package supplies
            // code, and the next service must obtain new boot-scoped authority.
            if let Some(original) = &existing {
                let now = directory(&source)?;
                if identity(&now)? != identity(original)? || !empty_install_dir(&now, uid)? {
                    return Err(invalid());
                }
            } else {
                absent(&source)?;
            }
            let boot = paths.boot()?;
            if pending_entry(&current, &boot)
                || current.zygisk_exposed_in(&boot)
                || current.maintenance_guard()
                    != vpnhide_core_rpc::recovery::MaintenanceGuard::Clear
                || !LegacyInventory::capture_owned(&paths.root, uid)?
                    .modules
                    .is_empty()
            {
                return Err(invalid());
            }
        }
        Ok(())
    };
    change(&staged, uid, true, recheck)?;
    crate::recovery::maybe_crash_for_test("install-discovery");
    recheck()?;
    let published = ImageFence::inspect_layout(incoming, None, Abi::Arm64, uid, Layout::Published)?;
    if !published.same_installation(&passive) {
        return Err(invalid());
    }
    published.require_running_owned(running, uid)
}

#[cfg(test)]
mod tests;
