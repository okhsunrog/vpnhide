# Update feeds

After a stable pair is published, `scripts/update-json.sh` generates
`update-core.json` for the root manager and `release.json` for the APK.
The release tag selects the download location. Each component keeps its
actual version. See [the publishing procedure](../docs/releasing.md#unified-distribution-and-legacy-feeds)
before generating the feeds. Never advertise a draft.

The existing kmod/KPM/Zygisk JSON files are frozen legacy compatibility data.
They are not the 2.0 distribution and the generator no longer updates them.
Do not redirect an old module feed to Core: its module identity and migration
requirements differ. Internal backend build inputs carry no updateJson field.
