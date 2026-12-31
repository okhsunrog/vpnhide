#!/bin/sh
# Privileged reads and settings go through Core. Only an explicit direct install
# may invoke the fixed manager command. Allow one exact call, not a whole file.
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SRC="$ROOT/lsposed/app/src/main"
installer="$SRC/kotlin/dev/okhsunrog/vpnhide/maintenance/RootCoreInstaller.kt"
allowed='                ProcessBuilder("su", "-c", installCommand(manager, archive.file))'
if [ "$(grep -Fxc "$allowed" "$installer")" != 1 ]; then
  echo "Expected exactly one verified Core installer entry point" >&2
  exit 1
fi
fail=0
check() {
  if grep -rHE --include='*.kt' --include='*.java' -e "$1" "$SRC" | grep -Fvx "$installer:$allowed"; then
    echo "app source must not $2" >&2
    fail=1
  fi
}
check '"su"' 'name the su binary'
check '"su[[:space:]]' 'run a su command line'
check '/s?bin/su\b' 'reference a su path'
check 'Runtime\.getRuntime\(\)\.exec' 'exec a process'
check 'ProcessBuilder\(' 'spawn a process'
check 'suExec' 'keep a su helper'
if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "OK only the direct Core installer can launch a process"
