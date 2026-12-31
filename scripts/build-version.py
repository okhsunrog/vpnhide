#!/usr/bin/env python3
"""Print the effective build version for vpnhide artifacts.

Used by every packaging step (module.prop, APK versionName, CI
artifact names) so dev builds are unambiguously identifiable at a
glance. Called from `app/build.gradle.kts` on every Gradle build, so
stays on stdlib only — Gradle shouldn't need `uv` / external deps to
assemble the APK.
"""

from __future__ import annotations

import argparse
import sys

from build_lib import candidate_code, get_build_version


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--with-code", action="store_true", help="Append an RC versionCode if set")
    args = parser.parse_args()
    version = get_build_version()
    print(version)
    if args.with_code and (code := candidate_code(version)) is not None:
        print(code)
    return 0


if __name__ == "__main__":
    sys.exit(main())
