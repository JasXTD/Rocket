#!/bin/bash
set -euo pipefail
umask 077
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS && ${GITHUB_REPOSITORY:-} == JasXTD/Rocket ]]
[[ ${ROCKET_MACOS_SANDBOX_DISPOSABLE_USER:-} == 1 && $(uname -m) == x86_64 && $(id -u) != 0 ]]
out="$RUNNER_TEMP/rocket-spelling-probe"
mkdir -m 700 "$out"
git fetch --no-tags --depth=1 origin 010ee12b88c9333249e2f928fc42e7ae96bf763f
git show 010ee12b88c9333249e2f928fc42e7ae96bf763f:crates/rocket-spell/src/macos.m > "$out/before.m"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  "$out/before.m" tools/tests/macos-spelling-contract.m -o "$out/before"
set +e
"$out/before" > "$out/before.json"
status=$?
set -e
[[ $status == 1 ]]
node - "$out/before.json" <<'JS'
const assert=require('node:assert/strict'),r=require(process.argv[2]);
assert.equal(r.passed,false);assert.equal(r.cases.length,9);
assert.deepEqual(r.cases.filter(c=>!c.passed).map(c=>c.case),['uncounted-empty-is-ambiguous','zero-words-echoed-orthography','partial-timeout','timeout-with-positive-count-and-orthography']);
JS
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  crates/rocket-spell/src/macos.m tools/tests/macos-spelling-contract.m -o "$out/after"
"$out/after" > "$out/after.json"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -framework AppKit \
  crates/rocket-spell/src/macos.m tools/tests/macos-spelling-timeout.m -o "$out/rocket-mcp"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -dynamiclib -framework AppKit \
  tools/tests/macos-spelling-observer.m -o "$out/observer.dylib"
codesign --force --sign - "$out/observer.dylib"
node tools/tests/test-macos-spelling-timeout.cjs "$out"
