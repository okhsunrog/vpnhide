//! Public version announcements. A release locates a pair of downloads. It
//! cannot authorize an installation or identify the running worker.
use crate::invalid;
use serde::{Deserialize, Serialize};
use std::io;

pub const RELEASES: &str = "https://github.com/okhsunrog/vpnhide/releases";
pub const FEED: &str =
    "https://raw.githubusercontent.com/okhsunrog/vpnhide/main/update-json/release.json";
pub const MAX_FEED_BYTES: usize = 4096;
pub const APK: &str = "vpnhide.apk";
pub const CORE: &str = "vpnhide-core.zip";
pub const DESCRIPTOR: &str = "vpnhide-core.descriptor.json";

type Version = [u32; 3];

fn decimal(value: &str) -> Option<u32> {
    if value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().ok()
    } else {
        None
    }
}

fn number(label: &str) -> Option<Version> {
    let mut parts = label.split('.');
    let version = [
        decimal(parts.next()?)?,
        decimal(parts.next()?)?,
        decimal(parts.next()?)?,
    ];
    parts.next().is_none().then_some(version)
}

pub(crate) fn release_number(label: &str) -> io::Result<&str> {
    number(label)
        .map(|_| label)
        .ok_or_else(|| invalid("expected MAJOR.MINOR.PATCH"))
}

fn normalized(label: &str) -> &str {
    let label = label.trim();
    label.strip_prefix('v').unwrap_or(label)
}

/// Only remove suffixes produced by git describe. A prerelease cannot be
/// ordered against a stable release by stripping everything after a dash.
fn installed(label: &str) -> Option<Version> {
    let label = normalized(label);
    let label = label.strip_suffix("-dirty").unwrap_or(label);
    let base = match label.split_once('-') {
        None => label,
        Some((base, suffix)) => {
            let (distance, hash) = suffix.split_once("-g")?;
            decimal(distance)?;
            if hash.is_empty() || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            base
        }
    };
    number(base).or_else(|| {
        let (major, minor) = base.split_once('.')?;
        Some([decimal(major)?, decimal(minor)?, 0])
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Components {
    Apk,
    Core,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Release {
    pub release: String,
    pub apk: String,
    pub core: String,
    pub rpc: u32,
}

impl Release {
    pub fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_FEED_BYTES {
            return Err(invalid("release announcement too large"));
        }
        let feed: Self = serde_json::from_slice(bytes).map_err(invalid)?;
        feed.validate()?;
        Ok(feed)
    }

    pub fn validate(&self) -> io::Result<()> {
        for label in [&self.release, &self.apk, &self.core] {
            release_number(label)?;
        }
        if self.rpc == 0 || number(&self.release) != number(&self.apk).max(number(&self.core)) {
            return Err(invalid("release must be the newest component version"));
        }
        Ok(())
    }

    /// No offer means no known upgrade. It doesn't establish that an absent
    /// or disconnected component is up to date.
    pub fn offer(&self, apk: &str, core: Option<&str>, local_rpc: u32) -> Option<Components> {
        let apk = installed(apk)?;
        let newer_apk = apk < number(&self.apk)?;
        let core = core.and_then(installed).filter(|v| *v != [0; 3]);
        let target_core = number(&self.core)?;
        let newer_core = core.is_some_and(|v| v < target_core);
        if self.rpc != local_rpc {
            // Direct users to the pair when upgrading past an RPC boundary.
            // Never offer a ZIP alone that this APK cannot talk to.
            return (self.rpc > local_rpc && newer_apk).then_some(Components::Both);
        }
        match (newer_apk, newer_core) {
            (true, true) => Some(Components::Both),
            (true, false) => Some(Components::Apk),
            (false, true) => Some(Components::Core),
            (false, false) => None,
        }
    }

    pub fn link(&self, components: Components) -> String {
        match components {
            Components::Apk => asset_url(&self.release, APK),
            Components::Core => asset_url(&self.release, CORE),
            Components::Both => format!("{RELEASES}/tag/v{}", self.release),
        }
    }
}

pub(crate) fn asset_url(tag: &str, asset: &str) -> String {
    format!("{RELEASES}/download/v{tag}/{asset}")
}

/// Component-only upgrades require a new signed descriptor. On first
/// installation the descriptor comes from the signed APK itself.
pub fn upgrade_descriptor_url(tag: &str) -> Option<String> {
    (number(tag)? >= [2, 0, 0]).then(|| asset_url(tag, DESCRIPTOR))
}

/// Repair without a socket must still work without contacting the feed.
/// Development builds and legacy releases have no known public Core pair.
pub fn recovery_url(apk: &str, needs_pair: bool) -> Option<String> {
    let tag = normalized(apk);
    if number(tag)? < [2, 0, 0] {
        return None;
    }
    Some(if needs_pair {
        format!("{RELEASES}/latest")
    } else {
        asset_url(tag, CORE)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const RELEASE: &[u8] = br#"{"release":"2.0.2","apk":"2.0.1","core":"2.0.2","rpc":55}"#;

    #[test]
    fn skipping_releases_and_updating_in_either_order() {
        let release = Release::parse(RELEASE).unwrap();
        for (apk, core, offer) in [
            ("2.0.0", Some("2.0.0"), Some(Components::Both)),
            ("2.0.1", Some("v2.0.0"), Some(Components::Core)),
            ("v2.0.0", Some("2.0.2"), Some(Components::Apk)),
            ("2.0.1", Some("2.0.2"), None),
            ("2.1.0", Some("2.1.0"), None),
            ("2.0.0", None, Some(Components::Apk)),
            ("2.0.1", None, None),
            ("2.0.1", Some("0.0.0"), None),
            ("2.0.1", Some("no build"), None),
            ("2.0.1-1-gabcdef-dirty", Some("2.0.2-dirty"), None),
            ("2.0.0-rc1", Some("2.0.0"), None),
        ] {
            assert_eq!(release.offer(apk, core, 55), offer, "{apk} {core:?}");
        }
        assert_eq!(release.offer("2.0.0", None, 54), Some(Components::Both));
        assert_eq!(release.offer("2.0.1", Some("2.0.0"), 56), None);
        assert_eq!(
            release.link(Components::Apk),
            format!("{RELEASES}/download/v2.0.2/vpnhide.apk")
        );
        assert_eq!(
            release.link(Components::Both),
            format!("{RELEASES}/tag/v2.0.2")
        );
    }

    #[test]
    fn apk_only_release_does_not_reoffer_the_same_core() {
        let release =
            Release::parse(br#"{"release":"2.0.1","apk":"2.0.1","core":"2.0.0","rpc":55}"#)
                .unwrap();
        assert_eq!(
            release.offer("2.0.0", Some("2.0.0"), 55),
            Some(Components::Apk)
        );
        assert_eq!(release.offer("2.0.1", Some("2.0.0"), 55), None);
    }

    #[test]
    fn retain_recognizable_development_labels_and_compare_numbers() {
        for name in ["0.6", "0.6.0", " v0.6.0-14-g1f2205e-dirty\n", "0.6.0-dirty"] {
            assert_eq!(installed(name), Some([0, 6, 0]));
        }
        assert!(installed("0.10.0") > installed("0.9.9"));
        for name in [
            "",
            "vv2.0.0",
            "v2.0.0-beta",
            "2.0.0-gabc",
            "2.0.0-3-g",
            "2.0.0-5-gxyz",
            "alpha.1",
        ] {
            assert_eq!(installed(name), None);
        }
    }

    #[test]
    fn never_use_external_urls_or_accept_inconsistent_labels() {
        let mut valid: serde_json::Value = serde_json::from_slice(RELEASE).unwrap();
        valid["url"] = "https://example.invalid/evil.apk".into();
        let parsed = Release::parse(&serde_json::to_vec(&valid).unwrap()).unwrap();
        assert_eq!(
            parsed.link(Components::Core),
            format!("{RELEASES}/download/v2.0.2/vpnhide-core.zip")
        );
        for (key, value) in [
            ("release", "2.0.3"),
            ("release", "v2.0.2"),
            ("release", "2.0.2/other"),
            ("apk", "2.1.0"),
            ("core", "1.2"),
            ("core", "2.0.2-dirty"),
            ("core", "../core"),
        ] {
            let mut bad = valid.clone();
            bad[key] = value.into();
            assert!(Release::parse(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        assert!(Release::parse(b"{}").is_err());
        valid["rpc"] = 0.into();
        assert!(Release::parse(&serde_json::to_vec(&valid).unwrap()).is_err());
        let mut excessive = RELEASE.to_vec();
        excessive.resize(MAX_FEED_BYTES + 1, b' ');
        assert!(Release::parse(&excessive).is_err());
    }
}
