//! Public distribution policy shared by the host CLI and update-feed generator.
//! Internal producer ZIPs are inputs, never separate user installations.
use crate::{
    archive::read_regular,
    invalid,
    release::{APK, CORE, DESCRIPTOR, Release, asset_url, release_number},
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
pub const PUBLIC_ASSETS: [&str; 3] = [APK, CORE, DESCRIPTOR];
pub fn select(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for name in PUBLIC_ASSETS {
        let path = root.join(name);
        let meta = fs::symlink_metadata(&path)?;
        let text = path
            .to_str()
            .ok_or_else(|| invalid("non-UTF8 public asset path"))?;
        if !meta.is_file() || meta.len() == 0 || text.contains(['\n', '\r', '\0']) {
            return Err(invalid("missing or invalid public asset"));
        }
        paths.push(path);
    }
    Ok(paths)
}
pub fn github_output(root: &Path, output: &Path) -> io::Result<()> {
    // Validate the complete set before appending a single Actions output.
    let paths = select(root)?;
    let mut body = String::from("files<<VPNHIDE_PUBLIC_ASSETS\n");
    for path in paths {
        body.push_str(
            path.to_str()
                .ok_or_else(|| invalid("non-UTF8 public asset path"))?,
        );
        body.push('\n');
    }
    body.push_str("VPNHIDE_PUBLIC_ASSETS\n");
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(output)?
        .write_all(body.as_bytes())
}

pub fn update_feed(repo: &Path, apk: Option<&str>) -> io::Result<()> {
    // A release always carries the pair. Only the component's versionCode
    // determines whether the root manager should offer its ZIP again.
    let bytes = read_regular(&repo.join("VERSION"), 256)?;
    let release = release_number(std::str::from_utf8(&bytes).map_err(invalid)?.trim())?;
    let raw = read_regular(&repo.join("core/module/module.prop"), 64 * 1024)?;
    let module = crate::module_prop::parse(std::str::from_utf8(&raw).map_err(invalid)?)?;
    let field = |key: &str| {
        module
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| invalid(format!("missing Core {key}")))
    };
    if field("id")? != "vpnhide_core" {
        return Err(invalid("wrong Core module identity"));
    }
    let label = field("version")?;
    let version = release_number(label.strip_prefix('v').unwrap_or(label))?;
    let code = field("versionCode")?.parse::<u32>().map_err(invalid)?;
    let announcement = Release {
        release: release.into(),
        apk: apk.unwrap_or(release).into(),
        core: version.into(),
        rpc: vpnhide_build_contract::RPC_VERSION,
    };
    announcement.validate()?;
    let manager = serde_json::json!({
        "version": format!("v{version}"),
        "versionCode": code,
        "zipUrl": asset_url(release, CORE),
        "changelog": "https://raw.githubusercontent.com/okhsunrog/vpnhide/main/update-json/changelog.md"
    });
    let parent = repo.join("update-json");
    fs::create_dir_all(&parent)?;
    write_feed(&parent, "update-core.json", &manager)?;
    write_feed(&parent, "release.json", &announcement)
}

fn write_feed(parent: &Path, name: &str, value: &impl serde::Serialize) -> io::Result<()> {
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(&serde_json::to_vec_pretty(value).map_err(invalid)?)?;
    staged.write_all(b"\n")?;
    staged.as_file().sync_all()?;
    staged.persist(parent.join(name)).map_err(|e| e.error)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn core_properties(repo: &Path, version: &str, code: &str) {
        let directory = repo.join("core/module");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("module.prop"),
            format!("id=vpnhide_core\nversion=v{version}\nversionCode={code}\n"),
        )
        .unwrap();
    }
    fn assets() -> tempfile::TempDir {
        let r = tempfile::tempdir().unwrap();
        for name in PUBLIC_ASSETS {
            fs::write(r.path().join(name), b"producer-verified fixture").unwrap();
        }
        r
    }
    #[test]
    fn public_set_excludes_all_backend_private_and_base_artifacts() {
        let r = assets();
        for name in [
            "vpnhide-core-base.zip",
            "vpnhide-kmod-android14-6.1.zip",
            "vpnhide-kpm.zip",
            "vpnhide-zygisk.zip",
            "private-fixture.apk",
        ] {
            fs::write(r.path().join(name), b"internal").unwrap();
        }
        assert_eq!(
            select(r.path())
                .unwrap()
                .iter()
                .map(|p| p.file_name().unwrap().to_str().unwrap())
                .collect::<Vec<_>>(),
            PUBLIC_ASSETS
        );
    }
    #[test]
    fn missing_empty_symlink_and_newline_paths_refuse_before_output() {
        let r = assets();
        for name in PUBLIC_ASSETS {
            let p = r.path().join(name);
            fs::remove_file(&p).unwrap();
            assert!(select(r.path()).is_err());
            fs::write(&p, []).unwrap();
            assert!(select(r.path()).is_err());
            fs::write(&p, b"restored").unwrap();
        }
        #[cfg(unix)]
        {
            let p = r.path().join("vpnhide-core.zip");
            fs::remove_file(&p).unwrap();
            std::os::unix::fs::symlink("vpnhide.apk", p).unwrap();
            assert!(github_output(r.path(), &r.path().join("out")).is_err());
            assert!(!r.path().join("out").exists());
        }
        let newline = r.path().join("bad\npath");
        fs::create_dir(&newline).unwrap();
        for name in PUBLIC_ASSETS {
            fs::write(newline.join(name), b"data").unwrap();
        }
        assert!(select(&newline).is_err());
    }
    #[test]
    fn exact_actions_allowlist_appends_without_overwriting_existing_outputs() {
        let r = assets();
        let o = r.path().join("output");
        fs::write(&o, b"previous=yes\n").unwrap();
        github_output(r.path(), &o).unwrap();
        let expected = format!(
            "previous=yes\nfiles<<VPNHIDE_PUBLIC_ASSETS\n{}\nVPNHIDE_PUBLIC_ASSETS\n",
            PUBLIC_ASSETS
                .iter()
                .map(|n| r.path().join(n).display().to_string())
                .collect::<Vec<_>>()
                .join("\n")
        );
        assert_eq!(fs::read_to_string(o).unwrap(), expected);
    }
    #[test]
    fn both_feeds_leave_legacy_clients_alone_and_retain_zero_padded_versions() {
        let r = tempfile::tempdir().unwrap();
        let d = r.path().join("update-json");
        fs::create_dir(&d).unwrap();
        for n in [
            "update-kmod-android14-6.1.json",
            "update-kpm.json",
            "update-zygisk.json",
        ] {
            fs::write(d.join(n), b"frozen legacy feed").unwrap();
        }
        fs::write(r.path().join("VERSION"), b"1.08.0\n").unwrap();
        core_properties(r.path(), "1.08.0", "10800");
        update_feed(r.path(), None).unwrap();
        let feed: serde_json::Value =
            serde_json::from_slice(&fs::read(d.join("update-core.json")).unwrap()).unwrap();
        assert_eq!(feed["version"], "v1.08.0");
        assert_eq!(feed["versionCode"], 10800);
        assert!(
            feed["zipUrl"]
                .as_str()
                .unwrap()
                .ends_with("/v1.08.0/vpnhide-core.zip")
        );
        assert!(PUBLIC_ASSETS.contains(&"vpnhide-core.zip"));
        for n in [
            "update-kmod-android14-6.1.json",
            "update-kpm.json",
            "update-zygisk.json",
        ] {
            assert_eq!(fs::read(d.join(n)).unwrap(), b"frozen legacy feed");
        }
        assert_eq!(fs::read_dir(d).unwrap().count(), 5);
    }
    #[test]
    fn an_apk_only_release_keeps_the_core_code_and_links_the_published_pair() {
        let r = tempfile::tempdir().unwrap();
        let repo = r.path();
        fs::write(repo.join("VERSION"), b"2.0.1\n").unwrap();
        core_properties(repo, "2.0.0", "20000");
        update_feed(repo, None).unwrap();
        let announcement =
            Release::parse(&fs::read(repo.join("update-json/release.json")).unwrap()).unwrap();
        assert_eq!(announcement.apk, "2.0.1");
        assert_eq!(announcement.core, "2.0.0");
        let path = repo.join("update-json/update-core.json");
        let feed = fs::read(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&feed).unwrap();
        assert_eq!(parsed["version"], "v2.0.0");
        assert_eq!(parsed["versionCode"], 20000);
        assert_eq!(
            parsed["zipUrl"],
            "https://github.com/okhsunrog/vpnhide/releases/download/v2.0.1/vpnhide-core.zip"
        );
        for (version, code) in [
            ("2.0.2-dev", "20002"),
            ("2.0.0-rc.1", "19901"),
            ("v2.0.2", "20002"),
            ("2.0.2", "invalid"),
        ] {
            core_properties(repo, version, code);
            assert!(update_feed(repo, None).is_err());
            assert_eq!(fs::read(&path).unwrap(), feed);
        }
    }

    #[test]
    fn core_only_release_advertises_the_original_apk_version() {
        let r = tempfile::tempdir().unwrap();
        let repo = r.path();
        fs::write(repo.join("VERSION"), b"2.0.3\n").unwrap();
        core_properties(repo, "2.0.3", "20003");
        update_feed(repo, Some("2.0.1")).unwrap();
        let bytes = fs::read(repo.join("update-json/release.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({
                "release":"2.0.3", "apk":"2.0.1", "core":"2.0.3",
                "rpc":vpnhide_build_contract::RPC_VERSION
            })
        );
        let saved = fs::read(repo.join("update-json/update-core.json")).unwrap();
        assert!(update_feed(repo, Some("../other")).is_err());
        assert_eq!(
            fs::read(repo.join("update-json/release.json")).unwrap(),
            bytes
        );
        assert_eq!(
            fs::read(repo.join("update-json/update-core.json")).unwrap(),
            saved
        );
    }

    #[test]
    fn invalid_or_overflowing_version_creates_no_feeds() {
        let r = tempfile::tempdir().unwrap();
        core_properties(r.path(), "2.0.0", "20000");
        for value in [
            "not-a-version",
            "2.0.0-rc.1",
            "1.2",
            "1.2.3.4",
            "-1.2.3",
            "1. 2.3",
            "18446744073709551615.0.0",
        ] {
            fs::write(r.path().join("VERSION"), value).unwrap();
            assert!(update_feed(r.path(), None).is_err());
            assert!(!r.path().join("update-json").exists());
        }
    }
}
