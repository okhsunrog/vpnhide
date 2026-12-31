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

/// Only the 1.3.1 → 2.0.0 transition has a reserved range below the final
/// versionCode. Candidates are exact installation targets, never feed entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Candidate(u8);

impl Candidate {
    pub fn parse(label: &str) -> Option<Self> {
        let digits = label.strip_prefix("2.0.0-rc.")?;
        if !(1..=2).contains(&digits.len()) || digits.starts_with('0') {
            return None;
        }
        Some(Self(decimal(digits)? as u8))
    }

    pub fn version_code(self) -> u32 {
        19_900 + u32::from(self.0)
    }
}

/// CI publishes only stable tags or an exact 2.0.0 candidate. Never
/// interpret an unknown suffix as permission to publish a stable release.
pub fn release_tag(tag: &str) -> io::Result<(&str, Option<Candidate>)> {
    let label = tag
        .strip_prefix('v')
        .ok_or_else(|| invalid("missing v prefix"))?;
    let candidate = Candidate::parse(label);
    if candidate.is_none() {
        release_number(label)?;
    }
    Ok((label, candidate))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Candidate(Candidate),
    Stable,
}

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
fn installed(label: &str) -> Option<(Version, Stage)> {
    let label = normalized(label);
    if let Some(rc) = Candidate::parse(label) {
        return Some(([2, 0, 0], Stage::Candidate(rc)));
    }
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
    let version = number(base).or_else(|| {
        let (major, minor) = base.split_once('.')?;
        Some([decimal(major)?, decimal(minor)?, 0])
    })?;
    Some((version, Stage::Stable))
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
        let newer_apk = apk < (number(&self.apk)?, Stage::Stable);
        let core = core.and_then(installed).filter(|(v, _)| *v != [0; 3]);
        let target_core = (number(&self.core)?, Stage::Stable);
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
    if Candidate::parse(tag).is_some() {
        // A newer incompatible worker needs an APK. Until 2.0 ships,
        // releases/latest may still point to 1.x.
        return Some(if needs_pair {
            RELEASES.to_owned()
        } else {
            asset_url(tag, CORE)
        });
    }
    if number(tag)? < [2, 0, 0] {
        return None;
    }
    Some(if needs_pair {
        format!("{RELEASES}/latest")
    } else {
        asset_url(tag, CORE)
    })
}

/// After a manual APK upgrade there may be no public 2.x announcement
/// yet. Only these paired builds promise a Core of exactly the APK version.
pub fn paired_upgrade<'a>(apk: &'a str, core: &str) -> Option<&'a str> {
    let tag = normalized(apk);
    let running = Candidate::parse(normalized(core))?;
    (tag == "2.0.0" || Candidate::parse(tag).is_some_and(|rc| rc > running)).then_some(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    const RELEASE: &[u8] = br#"{"release":"2.0.2","apk":"2.0.1","core":"2.0.2","rpc":55}"#;

    #[test]
    fn candidates_fit_between_the_last_legacy_and_first_stable_pair() {
        let mut previous = "1.3.1".to_string();
        let mut code = 10301;
        for index in 1..=99 {
            let tag = format!("v2.0.0-rc.{index}");
            let (version, candidate) = release_tag(&tag).unwrap();
            let next = candidate.unwrap().version_code();
            assert!(next > code && next < 20000);
            assert_eq!(next, 19900 + index);
            assert!(installed(&previous).unwrap() < installed(&tag).unwrap());
            assert!(installed(version).unwrap() < installed("2.0.0").unwrap());
            assert_eq!(installed(&tag), installed(version));
            previous = tag;
            code = next;
        }
        assert_eq!(release_tag("v2.0.0").unwrap(), ("2.0.0", None));
        for bad in [
            "2.0.0-rc.1",
            "v2.0.0-rc.0",
            "v2.0.0-rc.01",
            "v2.0.0-rc.100",
            "v2.0.0-rc.١",
            "v2.0.0-rc.",
            "v2.0.0-rc1",
            "v2.0.0-rc.1-dirty",
            "v2.0.0-rc.1-9-gabc",
            "v2.0.1-rc.1",
            "v2.0.0-beta.1",
            "v2.0.0\nfoo=bar",
        ] {
            assert!(release_tag(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn candidates_are_manual_installs_and_receive_stable_updates_in_either_order() {
        let stable =
            Release::parse(br#"{"release":"2.0.0","apk":"2.0.0","core":"2.0.0","rpc":55}"#)
                .unwrap();
        let rc = "2.0.0-rc.1";
        assert_eq!(stable.offer(rc, Some(rc), 55), Some(Components::Both));
        assert_eq!(stable.offer(rc, Some("2.0.0"), 55), Some(Components::Apk));
        assert_eq!(stable.offer("2.0.0", Some(rc), 55), Some(Components::Core));
        assert_eq!(stable.offer("2.0.0", Some("2.0.0"), 55), None);
        assert_eq!(stable.offer(rc, None, 54), Some(Components::Both));
        assert_eq!(stable.offer(rc, Some(rc), 56), None);
        assert_eq!(
            recovery_url(rc, false),
            Some(format!("{RELEASES}/download/v{rc}/vpnhide-core.zip"))
        );
        assert_eq!(recovery_url(rc, true).as_deref(), Some(RELEASES));
        assert_eq!(upgrade_descriptor_url(rc), None);
        assert_eq!(
            paired_upgrade("v2.0.0-rc.10", "v2.0.0-rc.9"),
            Some("2.0.0-rc.10")
        );
        assert_eq!(paired_upgrade("2.0.0", rc), Some("2.0.0"));
        for (apk, core) in [
            (rc, rc),
            (rc, "2.0.0"),
            (rc, "2.0.0-rc.2"),
            ("2.0.1", rc),
            ("2.0.0", "1.3.1"),
            (rc, "unknown"),
        ] {
            assert_eq!(paired_upgrade(apk, core), None);
        }
    }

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
            assert_eq!(installed(name), Some(([0, 6, 0], Stage::Stable)));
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
            ("release", "2.0.0-rc.1"),
            ("apk", "2.0.0-rc.1"),
            ("core", "2.0.0-rc.1"),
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
