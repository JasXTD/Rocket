// Release check against one clean, explicitly selected RustSec snapshot.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const {execFileSync, spawnSync} = require('node:child_process');

const root = path.resolve(__dirname, '..');
const lockfiles = ['Cargo.lock', 'tools/prototypes/macos-lua-wasm/Cargo.lock', 'vendor/epaint/Cargo.lock'];
const options = {cwd: root, encoding: 'utf8', windowsHide: true, maxBuffer: 8 * 1024 * 1024};

// An offline cargo-audit report can omit yanks, even when warnings are denied.
// Check the same bytes against the official sparse index, once per crate name.
async function checkRegistry(locks) {
  const names = new Map();
  for (const [file, lock] of locks) {
    const blocks = lock.toString().split(/^\[\[package\]\]\r?$/m).slice(1);
    if (!blocks.length) throw Error(file + ': no packages');
    for (const block of blocks) {
      if (!/^source\s*=/m.test(block)) continue;
      const name = /^name = "([a-zA-Z0-9_-]+)"\r?$/m.exec(block)?.[1];
      const version = /^version = "([^"]+)"\r?$/m.exec(block)?.[1];
      const checksum = /^checksum = "([a-f0-9]{64})"\r?$/m.exec(block)?.[1];
      if (!name || !version || !checksum || !/^source = "registry\+https:\/\/github\.com\/rust-lang\/crates\.io-index"\r?$/m.test(block)) {
        throw Error(file + ': cannot verify external package');
      }
      if (!names.has(name)) names.set(name, []);
      names.get(name).push({file, version, checksum});
    }
  }
  if (!names.size) throw Error('No registry packages to check');
  const entries = [...names];
  const issues = [];
  for (let i = 0; i < entries.length; i += 8) {
    const results = await Promise.allSettled(entries.slice(i, i + 8).map(async ([name, pins]) => {
      const key = name.toLowerCase();
      const prefix = key.length < 3 ? key.length : key.length === 3 ? '3/' + key[0] : key.slice(0, 2) + '/' + key.slice(2, 4);
      const response = await fetch('https://index.crates.io/' + prefix + '/' + key,
        {redirect: 'error', signal: AbortSignal.timeout(30000)});
      if (!response.ok) throw Error(name + ': registry HTTP ' + response.status);
      const records = (await response.text()).trim().split('\n').map(line => JSON.parse(line));
      for (const {file, version, checksum} of pins) {
        const record = records.find(r => r.name === name && r.vers === version);
        if (record?.cksum !== checksum || record.yanked !== false) {
          issues.push(file + ': ' + name + ' ' + version + (record?.yanked ? ' yanked' : ' missing or unverified'));
        }
      }
    }));
    for (const result of results) if (result.status === 'rejected') throw result.reason;
  }
  if (issues.length) throw Error(issues.sort().join('\n'));
  console.log('Verified crates.io checksums and yank status for ' + names.size + ' crates.');
}

async function audit(database, revision) {
  if (!database || !/^[a-f0-9]{40}$/.test(revision || '') || process.argv.length !== 4) {
    throw Error('Usage: node tools/audit-lockfiles.cjs ADVISORY_DB_DIRECTORY FULL_RUSTSEC_COMMIT');
  }
  const db = fs.realpathSync(database);
  const git = (...args) => execFileSync('git', ['--no-optional-locks', '-C', db, ...args], options).trim();
  function checkSnapshot() {
    if (fs.realpathSync(git('rev-parse', '--show-toplevel')) !== db || git('rev-parse', 'HEAD') !== revision ||
        git('status', '--porcelain', '--untracked-files=all', '--ignored=matching', '--', 'crates', 'rust') ||
        git('ls-files', '-v', '--', 'crates', 'rust').split('\n').some(entry => entry.endsWith('.md') && !entry.startsWith('H '))) {
      throw Error('The advisory database must be a clean checkout at ' + revision);
    }
  }
  checkSnapshot();
  const version = execFileSync('cargo-audit', ['audit', '--version'], options).trim();
  console.log(version + '\nRustSec ' + revision + ' (' + git('show', '-s', '--format=%cI', 'HEAD') + ')');
  const locks = lockfiles.map(file => [file, fs.readFileSync(path.join(root, file))]);
  for (const [file, lock] of locks) {
    const hash = crypto.createHash('sha256').update(lock).digest('hex');
    // Keep the advisory snapshot fixed.
    const run = spawnSync('cargo-audit', ['audit', '--db', db, '--no-fetch', '--deny', 'warnings', '--json', '--file', '-'],
      {...options, input: lock});
    if (run.error) throw run.error;
    if (!run.stdout) throw Error(file + ': ' + (run.stderr || 'cargo-audit returned no report').trim());
    const report = JSON.parse(run.stdout);
    const advisories = report.database?.['advisory-count'], packages = report.lockfile?.['dependency-count'];
    const settings = report.settings;
    if (!(advisories > 0 && packages > 0) || !Array.isArray(report.vulnerabilities?.list) ||
        !report.warnings || !settings || settings.ignore?.length !== 0 || settings.target_arch?.length !== 0 ||
        settings.target_os?.length !== 0 || settings.severity != null ||
        !['unmaintained', 'unsound', 'notice'].every(kind => settings.informational_warnings?.includes(kind))) {
      throw Error(file + ': incomplete or filtered cargo-audit report');
    }
    const issues = [...report.vulnerabilities.list, ...Object.values(report.warnings).flat()];
    console.log(file + ' — ' + packages + ' packages, ' + advisories + ' advisories, ' + issues.length + ' findings. SHA-256 ' + hash);
    for (const issue of issues) {
      console.error('  ' + issue.package?.name + ' ' + issue.package?.version + ' ' + (issue.advisory?.id || issue.kind));
    }
    if (run.status !== 0 || issues.length || report.vulnerabilities.found) {
      if (run.stderr) console.error(run.stderr.trim());
      process.exitCode = 1;
    }
  }
  await checkRegistry(locks);
  checkSnapshot();
}

module.exports = {checkRegistry};
if (require.main === module) audit(...process.argv.slice(2)).catch(error => {
  console.error(error.message);
  process.exitCode = 1;
});
