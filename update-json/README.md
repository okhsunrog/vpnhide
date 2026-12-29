# Update feeds

Only the unified Core has a current release update channel. After a release is
published, `scripts/update-json.sh` generates `update-core.json` for the public
`vpnhide-core.zip` asset. The release tag selects the download link.
The version and versionCode come from `core/module/module.prop` so that an
APK-only release can keep the previous Core version. Do not advertise a draft.

The existing kmod/KPM/Zygisk JSON files are frozen legacy compatibility data.
They are not the 2.0 distribution and the generator no longer updates them.
Do not redirect an old module feed to Core: its module identity and migration
requirements differ. Internal backend build inputs carry no updateJson field.
