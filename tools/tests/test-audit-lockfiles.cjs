'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {checkRegistry} = require('../audit-lockfiles.cjs');

test('the release gate requires an existing, unyanked, checksum-matched version', async t => {
  const record = {name: 'serde', vers: '1.0.228', cksum: 'a'.repeat(64), yanked: false};
  const lock = ['[[package]]', 'name = "serde"', 'version = "1.0.228"',
    'source = "registry+https://github.com/rust-lang/crates.io-index"',
    'checksum = "' + record.cksum + '"'].join('\r\n');
  const get = t.mock.method(globalThis, 'fetch', async url => {
    assert.equal(url, 'https://index.crates.io/se/rd/serde');
    return new Response(JSON.stringify(record));
  });
  const check = () => checkRegistry([['workspace', lock], ['vendor', lock]]);
  await check();
  assert.equal(get.mock.callCount(), 1);
  record.yanked = true;
  await assert.rejects(check(), /serde 1\.0\.228 yanked/);
  record.yanked = false;
  record.cksum = 'b'.repeat(64);
  await assert.rejects(check(), /unverified/);
  record.vers = '1.0.227';
  await assert.rejects(check(), /missing/);
  get.mock.mockImplementation(async () => new Response(null, {status: 503}));
  await assert.rejects(check(), /HTTP 503/);
});
