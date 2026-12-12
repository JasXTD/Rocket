'use strict';
// Execute the real input guards locally; do not dispatch or emulate privileged CI.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const cp = require('node:child_process');
const root = path.resolve(__dirname, '../..');
const bash = process.env.ROCKET_TEST_BASH || (process.platform === 'win32'
  ? path.join(process.env.ProgramFiles, 'Git/bin/bash.exe') : 'bash');
const workflows = [
  ['macos-arm64.yml', ['followups', 'platform', 'sandbox', 'desktop-integration', 'agent-security', 'agent-mcp', 'security-followups']],
  ['macos-wasm-prototype.yml', ['integration', 'prototype', 'complete-package', 'release-package']],
];

function runBlocks(text) {
  const lines = text.split(/\r?\n/), blocks = [];
  for (let i = 0; i < lines.length; i++) {
    const match = /^(\s*)run: \|$/.exec(lines[i]);
    if (!match) continue;
    const indent = match[1].length + 2, body = [];
    while (++i < lines.length && (!lines[i].trim() || /^\s*/.exec(lines[i])[0].length >= indent)) body.push(lines[i].slice(indent));
    i--;
    blocks.push(body.join('\n'));
  }
  return blocks;
}

// Read a job or step without including its siblings. Its own fields start at column zero.
function workflowBlock(source, heading) {
  const lines = source.split(/\r?\n/);
  const start = lines.indexOf(heading);
  assert.notEqual(start, -1, 'Missing workflow block ' + heading.trim());
  const indent = heading.search(/\S/);
  const body = [];
  for (const line of lines.slice(start + 1)) {
    if (line.trim() && line.search(/\S/) <= indent) break;
    body.push(line.slice(indent + 2));
  }
  return body.join('\n');
}

test('Agent security qualification uses public standard native runners and separates concurrent architectures', () => {
  const source=fs.readFileSync(path.join(root,'.github/workflows/macos-arm64.yml'),'utf8');
  assert.match(source,/if: \$\{\{ \(inputs\.checks != 'agent-security' && inputs\.checks != 'agent-mcp' && inputs\.checks != 'security-followups'\) \|\| github\.event\.repository\.private == false \}\}/);
  assert.match(source,/runs-on: \$\{\{ inputs\.architecture == 'x64' && 'macos-15-intel' \|\| 'macos-15' \}\}/);
  assert.match(source,/group: rocket-macos-preparation-\$\{\{ inputs\.architecture \}\}-\$\{\{ inputs\.checks \}\}/);
  assert.match(source,/timeout-minutes: \$\{\{ inputs\.checks == 'agent-mcp' && 40 \|\| \(inputs\.checks == 'agent-security' \|\| inputs\.checks == 'security-followups'\) && 30 \|\| 15 \}\}/);
  assert.match(source,/timeout-minutes: \$\{\{ inputs\.checks == 'agent-mcp' && 35 \|\| \(inputs\.checks == 'agent-security' \|\| inputs\.checks == 'security-followups'\) && 25 \|\| 15 \}\}/);
  assert.match(source,/if: \$\{\{ always\(\) && \(inputs\.checks == 'agent-security' \|\| inputs\.checks == 'agent-mcp' \|\| inputs\.checks == 'security-followups' \|\| !cancelled\(\)\) \}\}/);
  assert.match(source,/timeout-minutes: \$\{\{ \(inputs\.checks == 'agent-security' \|\| inputs\.checks == 'agent-mcp' \|\| inputs\.checks == 'security-followups'\) && 2 \|\| 15 \}\}/);
  const runner=runBlocks(source).find(b=>b.includes('test-agent-executable-security.sh'));
  assert(runner&&runner.includes('elif [ "$ROCKET_MACOS_CHECK_SCOPE" = agent-security ] || [ "$ROCKET_MACOS_CHECK_SCOPE" = agent-mcp ]; then'));
  assert(runner.includes('if [ "$ROCKET_MACOS_CHECK_SCOPE" = security-followups ]; then\n  bash tools/macos/test-security-followups.sh'));
  assert(runner.includes('tee "$RUNNER_TEMP/rocket-macos-invocation.log"'),'Keep an allowed log artifact for early failures');
});

test('Release packages require a public repository and a successful Defender scan', () => {
  const source = fs.readFileSync(path.join(root, '.github/workflows/macos-wasm-prototype.yml'), 'utf8');
  const guest = workflowBlock(source, '  guest:');
  const scan = workflowBlock(source, '  scan_git:');
  const mac = workflowBlock(source, '  mac:');
  const condition = block => block.match(/^if: \$\{\{ (.+) \}\}$/m)?.[1];

  assert.equal(condition(guest), "inputs.checks != 'release-package' || github.event.repository.private == false");
  assert.match(guest, /^runs-on: ubuntu-24\.04$/m);
  assert.equal(condition(scan), "inputs.checks == 'release-package' && github.event.repository.private == false");
  assert.match(scan, /^runs-on: windows-2025$/m);
  const defender = workflowBlock(scan, '  - name: Verify and scan the pinned Git source with Microsoft Defender');
  assert.match(defender, /^id: scan$/m);
  assert.match(defender, /^run: \.\/tools\/windows\/Scan-MacReleaseGit\.ps1$/m);
  assert.match(workflowBlock(scan, 'outputs:'), /^sha256: \$\{\{ steps\.scan\.outputs\.sha256 \}\}$/m);

  assert.match(mac, /^needs: \[guest, scan_git\]$/m);
  assert.equal(condition(mac), "!cancelled() && needs.guest.result == 'success' && " +
    "(inputs.checks != 'release-package' || (github.event.repository.private == false && needs.scan_git.result == 'success'))");
  const prepareGit = workflowBlock(mac, '  - name: Prepare a security-patched Git for native release tests');
  assert.equal(condition(prepareGit), "inputs.checks == 'release-package'");
  assert.match(prepareGit, /^  ROCKET_DEFENDER_SCANNED_GIT_SHA: \$\{\{ needs\.scan_git\.outputs\.sha256 \}\}$/m);
  assert.match(prepareGit, /^run: bash tools\/macos\/select-release-git\.sh$/m);

  const concurrency = workflowBlock(source, 'concurrency:');
  assert.match(concurrency, /^group: rocket-macos-wasm-\$\{\{ inputs\.architecture \}\}-\$\{\{ inputs\.checks \}\}$/m);
  assert.match(concurrency, /^cancel-in-progress: false$/m);
  assert.match(mac, /^runs-on: \$\{\{ inputs\.architecture == 'x64' && 'macos-15-intel' \|\| 'macos-15' \}\}$/m);
  assert.match(mac, /^timeout-minutes: \$\{\{ inputs\.checks == 'release-package' && \(inputs\.architecture == 'x64' && 50 \|\| 30\)/m);
  const checks = workflowBlock(mac, '  - name: Run only the selected Lua checks');
  assert.match(checks, /^timeout-minutes: \$\{\{ inputs\.checks == 'release-package' && \(inputs\.architecture == 'x64' && 45 \|\| 25\)/m);

  const guestUpload = workflowBlock(guest, '  - name: Retain guest and build evidence');
  const releaseUpload = workflowBlock(mac, '  - name: Retain release package and verification');
  const diagnostics = workflowBlock(mac, '  - name: Retain native qualification results');
  const failures = workflowBlock(mac, '  - name: Retain failed release diagnostics');
  assert.equal(condition(releaseUpload), "success() && inputs.checks == 'release-package'");
  assert.match(releaseUpload, /^  path: \$\{\{ runner\.temp \}\}\/release-artifact\/$/m);
  assert.match(releaseUpload, /^  if-no-files-found: error$/m);
  assert.equal(condition(diagnostics), "always() && inputs.checks != 'release-package' && !cancelled()");
  assert.match(diagnostics, /^timeout-minutes: 2$/m);
  assert.equal(condition(failures), "failure() && inputs.checks == 'release-package' && !cancelled()");
  assert.match(failures, /^timeout-minutes: 2$/m);
  assert.match(failures, /^  name: lua-mac-failure-/m);
  assert.doesNotMatch(failures, /release-artifact|\.zip|\.wasm|\.key|\.keychain|cargo-home|root-target/);
  for (const upload of [guestUpload, releaseUpload, diagnostics, failures]) {
    assert.match(upload, /^uses: actions\/upload-artifact@[a-f0-9]{40}\b/m);
    assert.match(upload, /^  retention-days: 1$/m);
  }
});

function failedReleasePaths() {
  const source = fs.readFileSync(path.join(root, '.github/workflows/macos-wasm-prototype.yml'), 'utf8');
  const mac = workflowBlock(source, '  mac:');
  const step = workflowBlock(mac, '  - name: Retain failed release diagnostics');
  const inputs = workflowBlock(step, 'with:');
  assert.equal(inputs.match(/^path:/gm)?.length, 1);
  return workflowBlock(inputs, 'path: |').split('\n').filter(Boolean);
}

test('Failed Mac releases retain the native spelling report even before evidence collection starts', () => {
  const script = fs.readFileSync(path.join(root, 'tools/macos/test-lua-integration.sh'), 'utf8');
  const report = script.match(/^\s*"\$out\/spelling-contract" > "\$out\/([^"]+\.json)"$/m);
  assert.ok(report, 'Expected the native spelling check to write its JSON report');
  assert.ok(failedReleasePaths().includes('${{ runner.temp }}/prototype-results/' + report[1]));
});

test('Failed Mac releases upload exactly the approved logs and evidence', () => {
  const expected = [
    'prototype-bootstrap.log',
    'prototype-results/*.log',
    'prototype-results/spelling-contract.json',
    'prototype-results/evidence/*.json',
    'prototype-results/evidence/*.png',
    'prototype-results/evidence/*.log',
  ].map(file => '${{ runner.temp }}/' + file);
  assert.deepEqual(failedReleasePaths().sort(), expected.sort());
});

for (const [name, modes] of workflows) {
  const source = fs.readFileSync(path.join(root, '.github/workflows', name), 'utf8');
  test(name + ': manual, read-only, pinned actions and no shell interpolation', () => {
    assert.match(source, /^on:\n  workflow_dispatch:/m);
    assert.doesNotMatch(source, /^\s*(?:pull_request(?:_target)?|push|workflow_run|schedule|repository_dispatch):/m);
    assert.doesNotMatch(source, /(?:write-all|:\s*write\b|secrets\.|self-hosted)/);
    const uses = [...source.matchAll(/^\s*-?\s*uses:\s*(\S+)/gm)].map(m => m[1]);
    assert(uses.length >= 2);
    for (const action of uses) assert.match(action, /^actions\/(?:checkout|upload-artifact)@[a-f0-9]{40}$/);
    const checkouts = uses.filter(x => x.startsWith('actions/checkout@')).length;
    assert.equal((source.match(/persist-credentials: false/g) || []).length, checkouts);
    const runs = runBlocks(source);
    assert(runs.length >= 2);
    for (const body of runs) assert(!body.includes('${{'), 'GitHub expressions must enter shell steps through quoted environment variables');
  });
  test(name + ': actual guard accepts known modes and refuses injected values', () => {
    const guard = runBlocks(source).find(b => b.includes('case "$ROCKET_MACOS_CHECK_SCOPE" in'));
    assert(guard, 'Validate inputs before checking out/building any source');
    assert(source.indexOf('- name: Validate requested checks') < source.indexOf('uses: actions/checkout@'));
    const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'rocket-ci-input-'));
    const marker = path.join(temp, 'must-not-exist');
    const env = { ...process.env };
    delete env.BASH_ENV; delete env.ENV;
    try {
      const run = (mode,arch='arm64') => cp.spawnSync(bash, ['--noprofile', '--norc', '-c', guard], {
        cwd: temp, env: { ...env, ROCKET_MACOS_CHECK_SCOPE: mode, ROCKET_REQUESTED_MAC_ARCH: arch }, encoding: 'utf8', windowsHide: true, timeout: 10000,
      });
      for (const arch of ['arm64','x64']) for (const mode of modes) {
        const result = run(mode,arch);
        assert.ifError(result.error); assert.equal(result.status, 0, mode);
      }
      for (const arch of ['', 'intel', 'self-hosted', '$(touch must-not-exist)', 'x64\ntouch must-not-exist']) {
        const result = run(modes[0],arch);
        assert.ifError(result.error); assert.equal(result.status, 2);
        assert.match(result.stderr, /Unsupported architecture selection/);
        assert(!fs.existsSync(marker), 'Architecture input must never execute as shell code');
      }
      for (const mode of ['', 'unknown', "'; touch must-not-exist; #", '$(touch must-not-exist)', 'integration\ntouch must-not-exist']) {
        const result = run(mode);
        assert.ifError(result.error); assert.equal(result.status, 2);
        assert.match(result.stderr, /Unsupported check selection/);
        assert(!fs.existsSync(marker), 'Input must never execute as shell code');
      }
      assert.deepEqual(fs.readdirSync(temp), []);
    } finally { fs.rmdirSync(temp); }
  });
}
