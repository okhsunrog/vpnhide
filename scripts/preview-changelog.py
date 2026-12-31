#!/usr/bin/env -S uv run --script
#
# /// script
# requires-python = ">=3.12"
# ///
"""Print the pending (fragments-only) changelog to stdout.

Between releases `CHANGELOG.md` intentionally contains only released
versions — that's what stops PRs from conflicting on it. To see what's
accumulated under `changelog.d/` run this script. It writes nothing.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from changelog_lib import (  # type: ignore[import-not-found]
    load_fragments,
    load_json,
    render_unreleased_md,
    rotate_fragments_into_history,
)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apk-version", help="Print preview APK history as JSON for this build")
    args = parser.parse_args()
    fragments = load_fragments()
    if args.apk_version:
        history = load_json()
        rotate_fragments_into_history(history, fragments, args.apk_version)
        print(json.dumps(history, ensure_ascii=False))
    else:
        print(render_unreleased_md(fragments), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main())
