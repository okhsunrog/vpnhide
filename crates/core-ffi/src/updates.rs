//! The foreground and WorkManager share an immutable public announcement.
use std::sync::Arc;
use vpnhide_artifact_model::release::{self, Components, Release};

#[derive(uniffi::Object)]
pub struct PublishedRelease(Release);

#[derive(uniffi::Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTarget {
    Apk,
    Core,
    Both,
}

#[derive(uniffi::Record, Debug)]
pub struct AvailableUpdate {
    pub target: UpdateTarget,
    pub release: String,
    pub apk_version: String,
    pub core_version: String,
    pub url: String,
    pub core_descriptor_url: Option<String>,
    pub notification_key: String,
}

#[uniffi::export]
impl PublishedRelease {
    /// A combined notification already included both downloads. If the
    /// worker disconnects or one component updates, don't repeat the other.
    pub fn notification(
        &self,
        apk: String,
        running_core: Option<String>,
        previous: Option<String>,
    ) -> Option<AvailableUpdate> {
        let update = self.offer(apk, running_core)?;
        if let Some(key) = previous {
            if key == update.notification_key {
                return None;
            }
            if let Some((apk, core)) = key.strip_prefix("both/").and_then(|v| v.split_once('/'))
                && match update.target {
                    UpdateTarget::Apk => apk == update.apk_version,
                    UpdateTarget::Core => core == update.core_version,
                    UpdateTarget::Both => false,
                }
            {
                return None;
            }
        }
        Some(update)
    }

    pub fn offer(&self, apk: String, running_core: Option<String>) -> Option<AvailableUpdate> {
        let feed = &self.0;
        let scope = feed.offer(
            &apk,
            running_core.as_deref(),
            vpnhide_core_rpc::PROTOCOL_VERSION,
        )?;
        Some(self.update(scope))
    }

    /// A Core-only release republishes the unchanged APK. Its embedded
    /// descriptor still names the previous Core. On a new installation
    /// prefer the current pair, avoiding an extra install and reboot.
    pub fn core_for_install(&self, apk: String) -> Option<AvailableUpdate> {
        let feed = &self.0;
        (feed.rpc == vpnhide_core_rpc::PROTOCOL_VERSION
            && feed.apk == apk
            && feed.core == feed.release
            && feed.apk != feed.release)
            .then(|| self.update(Components::Core))
    }
}

impl PublishedRelease {
    fn update(&self, scope: Components) -> AvailableUpdate {
        let feed = &self.0;
        let (target, key) = match scope {
            Components::Apk => (UpdateTarget::Apk, feed.apk.clone()),
            Components::Core => (UpdateTarget::Core, format!("core/{}", feed.core)),
            Components::Both => (
                UpdateTarget::Both,
                format!("both/{}/{}", feed.apk, feed.core),
            ),
        };
        AvailableUpdate {
            target,
            release: feed.release.clone(),
            apk_version: feed.apk.clone(),
            core_version: feed.core.clone(),
            url: feed.link(scope),
            core_descriptor_url: (scope == Components::Core)
                .then(|| release::upgrade_descriptor_url(&feed.release))
                .flatten(),
            notification_key: key,
        }
    }
}

#[uniffi::export]
pub fn parse_published_release(bytes: Vec<u8>) -> Option<Arc<PublishedRelease>> {
    Some(Arc::new(PublishedRelease(Release::parse(&bytes).ok()?)))
}

#[uniffi::export]
pub fn public_release_feed_url() -> String {
    release::FEED.into()
}

#[uniffi::export]
pub fn release_feed_limit() -> u32 {
    release::MAX_FEED_BYTES as u32
}

#[uniffi::export]
pub fn core_recovery_url(apk: String, needs_pair: bool) -> Option<String> {
    release::recovery_url(&apk, needs_pair)
}

/// Local repair after the user installed the next APK over a running RC.
/// The matching signed descriptor is already inside this APK.
#[uniffi::export]
pub fn paired_core_update(apk: String, running_core: Option<String>) -> Option<AvailableUpdate> {
    let tag = release::paired_upgrade(&apk, running_core.as_deref()?)?;
    Some(AvailableUpdate {
        target: UpdateTarget::Core,
        release: tag.to_owned(),
        apk_version: tag.to_owned(),
        core_version: tag.to_owned(),
        url: release::recovery_url(tag, false)?,
        core_descriptor_url: None,
        notification_key: format!("core/{tag}"),
    })
}

/// When the app process was started by WorkManager, do not start a state
/// observer just to read the worker version. Never send local data to the feed.
#[uniffi::export(async_runtime = "tokio")]
pub async fn read_running_core_build(socket_path: String) -> Option<String> {
    let client = vpnhide_core_client::CoreClient::connect(socket_path);
    client
        .running_build()
        .await
        .ok()
        .flatten()
        .map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrelated_release_does_not_repeat_an_apk_notification() {
        let check = |tag: &str| {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "release": tag, "apk": "2.0.1", "core": tag,
                "rpc": vpnhide_core_rpc::PROTOCOL_VERSION
            }))
            .unwrap();
            let feed = parse_published_release(bytes).unwrap();
            feed.offer("2.0.0".into(), None).unwrap()
        };
        let first = check("2.0.1");
        let second = check("2.0.2");
        assert_eq!(first.target, UpdateTarget::Apk);
        assert_eq!(first.notification_key, second.notification_key);
        assert!(second.url.ends_with("/v2.0.2/vpnhide.apk"));
    }

    #[test]
    fn reused_apk_can_install_its_new_core_directly_without_a_worker() {
        let feed = |rpc| {
            PublishedRelease(Release {
                release: "2.0.3".into(),
                apk: "2.0.1".into(),
                core: "2.0.3".into(),
                rpc,
            })
        };
        let rpc = vpnhide_core_rpc::PROTOCOL_VERSION;
        let update = feed(rpc).core_for_install("2.0.1".into()).unwrap();
        assert_eq!(update.target, UpdateTarget::Core);
        assert!(update.url.ends_with("/v2.0.3/vpnhide-core.zip"));
        assert!(
            update
                .core_descriptor_url
                .unwrap()
                .ends_with("/v2.0.3/vpnhide-core.descriptor.json")
        );
        assert!(feed(rpc).core_for_install("2.0.0".into()).is_none());
        assert!(feed(rpc + 1).core_for_install("2.0.1".into()).is_none());
    }

    #[tokio::test]
    async fn offline_core_needs_no_installation_or_state_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("offline");
        assert_eq!(
            read_running_core_build(socket.display().to_string()).await,
            None
        );
        assert!(!socket.exists());
    }
}
