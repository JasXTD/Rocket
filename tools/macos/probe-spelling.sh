#!/bin/bash
set -euo pipefail
umask 077
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS && ${GITHUB_REPOSITORY:-} == JasXTD/Rocket ]]
[[ ${ROCKET_MACOS_SANDBOX_DISPOSABLE_USER:-} == 1 && $(uname -m) == x86_64 && $(id -u) != 0 ]]
out="$RUNNER_TEMP/rocket-spelling-probe"
mkdir -m 700 "$out"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  crates/rocket-spell/src/macos.m tools/tests/macos-spelling-cold.m -o "$out/rocket-mcp"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -dynamiclib -framework AppKit \
  tools/tests/macos-spelling-observer.m -o "$out/observer.dylib"
codesign --force --sign - "$out/observer.dylib"
result=0
for cycle in 0 1 2 3; do
  for mode in automatic explicit empty-first; do
    # Only this disposable runner account's exact spelling service is restarted.
    if [[ $cycle -ge 2 ]]; then
      set +e
      /usr/bin/killall -u "$(id -un)" AppleSpell > /dev/null 2>&1
      status=$?
      set -e
      [[ $status == 0 || $status == 1 ]]
    fi
    ROCKET_SPELL_OBSERVE=1 DYLD_INSERT_LIBRARIES="$out/observer.dylib" \
      "$out/rocket-mcp" "$mode" > "$out/$cycle-$mode.json" 2> "$out/$cycle-$mode.log" || result=1
  done
done
exit "$result"
