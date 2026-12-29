use std::io;

/// Read the simple module.prop format shared by Core and release tooling.
/// Ambiguous escapes, continuations and duplicate keys cannot establish
/// that the manager has no effective custom installer.
pub fn parse(raw: &str) -> io::Result<std::collections::BTreeMap<String, String>> {
    let invalid = || crate::invalid("invalid module.prop");
    let mut properties = std::collections::BTreeMap::new();
    for line in raw
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with(['#', '!']))
    {
        if line.contains('\\') {
            return Err(invalid());
        }
        let (key, value) = line.split_once('=').ok_or_else(invalid)?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || properties.insert(key.into(), value.trim().into()).is_some()
        {
            return Err(invalid());
        }
    }
    Ok(properties)
}

#[test]
fn properties_do_not_guess_escaped_or_duplicate_installer_semantics() {
    for raw in [
        "metamodule:true",
        "metamodule true",
        "metamodule=tr\\ue",
        "metamodule=true\nmetamodule=false",
    ] {
        assert!(parse(raw).is_err(), "{raw}");
    }
    assert_eq!(
        parse("# comment\nmetamodule = true\n").unwrap()["metamodule"],
        "true"
    );
}
