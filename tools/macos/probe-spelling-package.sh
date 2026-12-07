#!/bin/bash
set -euo pipefail
umask 077
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_OS:-} == macOS && ${GITHUB_REPOSITORY:-} == JasXTD/Rocket ]]
[[ ${ROCKET_MACOS_SANDBOX_DISPOSABLE_USER:-} == 1 && $(uname -m) == x86_64 && $(id -u) != 0 ]]
out="$RUNNER_TEMP/rocket-spelling-package"
mkdir -m 700 "$out"
exec > >(tee "$out/preparation.log") 2>&1
release=47455bba97325f1c93d5b50b6acf1b20be331fea
archive=Rocket-0.92.8-macos-x64-preview.zip
curl --proto '=https' --proto-redir '=https' -fsSL --max-time 180 \
  "https://github.com/JasXTD/Rocket/releases/download/v0.92.8/$archive" -o "$out/$archive"
printf '%s  %s\n' 77bd8b89adfaac94413452106f83112cd2f85a500e533c90da55c9e53f874ad7 "$out/$archive" | shasum -a 256 --check --status
ditto -x -k "$out/$archive" "$out/released"
# Match the package's own notices and metadata, not this newer source tree.
# The two first-party verifier scripts are unchanged between these revisions.
git fetch --no-tags --depth=1 origin "$release"
mkdir "$out/verifier"
git archive "$release" tools/macos/bundle.cjs tools/macos/lua-helper.cjs Cargo.toml \
  LICENSE-MIT LICENSE-APACHE THIRD-PARTY-NOTICES.md \
  runtime/fonts/noto-sans-cjk/2.004/LICENSE runtime/fonts/noto-sans-cjk/2.004/NOTICE \
  runtime/fonts/noto-emoji/3.002/LICENSE runtime/fonts/noto-emoji/3.002/NOTICE > "$out/verifier.tar"
tar -xf "$out/verifier.tar" -C "$out/verifier"
cmp tools/macos/bundle.cjs "$out/verifier/tools/macos/bundle.cjs"
cmp tools/macos/lua-helper.cjs "$out/verifier/tools/macos/lua-helper.cjs"
node "$out/verifier/tools/macos/bundle.cjs" verify "$out/released/package"
export ROCKET_MCP_EXE="$out/released/package/Rocket.app/Contents/MacOS/rocket-mcp"
export ROCKET_MCP_RESULTS="$out/mcp"
export ROCKET_SPELL_OBSERVER="$out/observer.dylib"
xcrun clang -arch x86_64 -mmacosx-version-min=15.0 -fobjc-arc -fblocks -Wall -Wextra -Werror -dynamiclib -framework AppKit \
  tools/tests/macos-spelling-observer.m -o "$ROCKET_SPELL_OBSERVER"
codesign --force --sign - "$ROCKET_SPELL_OBSERVER"
unset ROCKET_SPELL_TEST_MODE
result=0
for attempt in 1 2 3; do
  # Same native menus, profile/Keychain and typing sequence as release acceptance.
  # This explicit diagnostic mode stops before Lua or terminal execution.
  node tools/tests/test-mcp-macos-package.cjs --spelling-diagnostic || result=1
done
exit "$result"
