#!/bin/bash
set -euo pipefail
umask 077
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS && ${GITHUB_REPOSITORY:-} == JasXTD/Rocket ]]
[[ ${ROCKET_MACOS_SANDBOX_DISPOSABLE_USER:-} == 1 && $(uname -m) == x86_64 && $(id -u) != 0 ]]
out="$RUNNER_TEMP/rocket-spelling-probe"
mkdir -m 700 "$out"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  crates/rocket-spell/src/macos.m tools/tests/macos-spelling-timeout.m -o "$out/rocket-mcp"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -dynamiclib -framework AppKit \
  tools/tests/macos-spelling-observer.m -o "$out/observer.dylib"
codesign --force --sign - "$out/observer.dylib"

node tools/tests/test-macos-spelling-timeout.cjs "$out"
exit 0
