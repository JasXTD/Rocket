// Release check against one clean, explicitly selected RustSec snapshot.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const {execFileSync, spawnSync} = require('node:child_process');

const root = path.resolve(__dirname, '..');
const lockfiles = ['Cargo.lock', 'tools/prototypes/macos-lua-wasm/Cargo.lock', 'vendor/epaint/Cargo.lock'];
const options = {cwd: root, encoding: 'utf8', windowsHide: true, maxBuffer: 8 * 1024 * 1024};

function audit(database, revision) {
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
  for (const file of lockfiles) {
    const lock = fs.readFileSync(path.join(root, file));
    const hash = crypto.createHash('sha256').update(lock).digest('hex');
    // Scan the exact bytes whose hash is recorded. No registry or database fetch occurs.
    const run = spawnSync('cargo-audit', ['audit', '--db', db, '--no-fetch', '--no-yanked', '--deny', 'warnings', '--json', '--file', '-'],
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
  checkSnapshot();
}

try {
  audit(...process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
