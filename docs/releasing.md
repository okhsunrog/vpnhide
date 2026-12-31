# Releasing

> **Current scripts.** The [agreed release model](rfcs/0009-release-and-compatibility.md) uses numeric project tags and retains unchanged signed artifacts. The tooling below still bumps the components together. Check the [release gates](../ROADMAP.md#final-build-and-acceptance-gates) before preparing 2.0.

## Model

- `VERSION` file = **the last stable version** on `main`. It is only modified by `release.py`.
- `changelog.d/*.md` = work in progress. One Markdown file per unreleased entry, accumulated via `./scripts/changelog.py` during normal development. See [changelog.md](changelog.md).
- Intermediate builds (main, feature branches, local) get a version string derived from `git describe` — propagated into `module.prop` / APK `versionName` at build time. See [build versions](#build-versions) below.

## 2.0 release candidates

Use a fresh tag of the form `v2.0.0-rc.N` on the tested commit, with N from
1 to 99 and no leading zero. Check the planned label locally with
`tools/vpnhide-tooling distribution tag --tag v2.0.0-rc.1`. The command only
prints JSON. Do not run `release.py`, rotate the changelog or generate feeds
for an RC.

1. When the maintainer decides to distribute a candidate, push its tag.
   CI validates the tag and builds a matching APK and full Core. Both get
   versionCode 19900 + N. Android can upgrade 1.3.1 (10301) in place, then
   upgrade any candidate to 2.0.0 (20000) with the same signing certificate.
2. Check the draft's **Pre-release** flag, tag, APK, unified ZIP and signed
   descriptor. CI previews pending fragments for the draft and the APK.
   Leave the candidate out of Latest. Publish only after explicit approval.
3. Give volunteers the specific Pre-release page. A private draft cannot serve
   the APK's Core download. Each subsequent RC is a manual opt-in. Use a new
   number even for a small fix so installed APKs retain their signed Core pair.
4. Follow the stable procedure below for 2.0.0. The stable announcement reaches
   RC users through the ordinary APK update check. Their Core ZIP omits
   `updateJson` because the first stable Core feed does not exist yet.

## Cutting a release

1. Make sure everything you want in the release is merged to `main` and `changelog.d/` contains exactly the fragments that should appear in the release notes.
2. Run the release script with the new version:
   ```sh
   ./scripts/release.py 0.6.2
   ```
   Atomically:
   - rotates every fragment under `changelog.d/` into `history[0]` with `version: "0.6.2"` and deletes the fragment files,
   - writes `0.6.2` to `VERSION`,
   - patches `versionName`/`versionCode` in every module.prop, Cargo.toml, and `build.gradle.kts`,
   - regenerates `CHANGELOG.md` and `update-json/changelog.md`.
3. Commit, tag, push:
   ```sh
   git commit -am "chore: release v0.6.2"
   git tag v0.6.2
   git push
   git push origin v0.6.2
   ```
4. Wait for CI to finish the build. CI creates a **draft** GitHub release with only the public APK, unified Core ZIP and signed descriptor attached and release notes extracted from `CHANGELOG.md` — review it on the Releases page and click **Publish release** when you're happy.
5. Once both installable files are public, generate the APK and root-manager update feeds.
   ```sh
   ./scripts/update-json.sh
   ```
6. Commit and push. Stage the directory explicitly: the first release that ships
   a new module (2.0's `update-core.json`) creates an untracked file that
   `commit -a` would leave out.
   ```sh
   git add update-json
   git commit -m "chore: update-json for v0.6.2"
   git push
   ```

## Why update-json is a separate commit

Update-json **must** be committed *after* the GitHub release is **published** (i.e. after you promote the draft to public). Magisk and KSU fetch these files to decide whether an update is available, then download the zip from the URL inside. Draft releases are private — their asset URLs require auth — so update-json must not point at them.

## Notes

- `versionCode` is derived automatically by `release.py` as `major*10000 + minor*100 + patch` (e.g. `0.6.2` → `602`).
- If `changelog.d/` is empty when you run `release.py`, it warns but proceeds — useful for version-only bumps.
- `release.py` refuses to release a version that already exists in `history[]`.

## Build versions

Every packaging step runs `./scripts/build-version.py` to compute the version string stamped into the artifact:

- **On a release tag `vX.Y.Z`:** `X.Y.Z`
- **On an exact candidate tag:** `2.0.0-rc.N` with the candidate versionCode
- **N commits after the nearest tag:** `X.Y.Z-N-gSHA` (the git describe format)
- **Working tree dirty:** additional `-dirty` suffix
- **No git / no tags:** falls back to the `VERSION` file

This string goes into:

- `module.prop` `version=...` (visible in the Magisk/KSU manager app)
- The Core worker's `hello` reply, stamped from the same value before compilation.
  The APK can distinguish the running build from the installed module during an update.
- APK `versionName` (visible in Android Settings → Apps, diagnostic debug zip, `BuildConfig.VERSION_NAME`)
- Inside the zip filenames (only for release tags; dev artifacts in CI keep a stable name)

The committed `module.prop` files are **not** modified — `kmod/build.py` and `zygisk/build.py` stage a copy, patch the version there, and zip. `lsposed/app/build.gradle.kts` evaluates `build-version.py` at configure time and sets `versionName` dynamically.

Outside exact candidate builds, `versionCode` stays at the value baked in by
the last `release.py` run.


## Unified distribution and legacy feeds

`tools/vpnhide-tooling distribution select` is the release allowlist: APK, complete Core ZIP
and signed descriptor. Component/base ZIPs are internal assembly inputs. Their
producer metadata has no independent updateJson channel.

Stable tag builds pass the URL of `main/update-json/update-core.json` to the Core packager.
Branch and local builds omit `updateJson` by default.
Run `scripts/update-json.sh` at the release revision **after** publication.
It writes both files under `update-json/` for the same `VERSION` tag.

- `update-core.json` gives the manager the version and versionCode from
  `core/module/module.prop` and the link to the tag's full ZIP.
- `release.json` announces `release`, `apk`, `core` (numeric X.Y.Z strings)
  and `rpc` (the numeric protocol of the pair). The default APK version is
  the tag. A Core-only release retaining APK 2.0.1 would pass
  `--apk-version 2.0.1`. The APK and optional WorkManager job both use the
  [shared comparison](../crates/artifact-model/src/release.rs). Only the known
  repository, tag and asset names can form a download link. An announcement
  grants no installation authority.

The generator reads source metadata and cannot verify a published ZIP. The
release tooling still needs independent component selection and verification.

Existing `update-kmod-*`, `update-kpm` and `update-zygisk` files are frozen compatibility data
for old installations and must not be rewritten to nonexistent 2.0 assets or
redirected to a different module identity. Do not publish an update feed for a
draft release or use it as a substitute for paired APK/Core compatibility.
