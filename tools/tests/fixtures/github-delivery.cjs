// GitHub.com protocol on the marked loopback transport only. These are the native
// Actions fixture's extra routes and UI journeys for --delivery.
'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto'), fs = require('node:fs'), path = require('node:path');

module.exports = (root, branch, head) => {
  const name = 'Rocket-arm64.zip', bytes = Buffer.from([0x50, 0x4b, 0, 0xff, 42, 11]);
  const file = path.join(root, name);
  fs.writeFileSync(file, bytes);
  const tag = 'v1.4.0', title = 'Rocket 1.4', notes = 'Workflow dispatch and draft publishing in Rocket.';
  const workflow = { id: 88, name: 'Build macOS', path: '.github/workflows/macos-arm64.yml', state: 'active' };
  let draft, tagHead, completeUpload, ref = head;
  const published = { id: 41, name: 'Rocket 1.3', body: null, tag_name: 'v1.3.0', target_commitish: branch, draft: false, prerelease: false,
    created_at: '2026-11-02T10:00:00Z', published_at: '2026-11-02T10:05:00Z', author: { login: 'mchen' },
    html_url: 'https://github.com/team/sample/releases/tag/v1.3.0',
    assets: [{ id: 70, name: 'Rocket-1.3.0.zip', state: 'uploaded', size: 4096, download_count: 1284, digest: 'sha256:' + 'ab'.repeat(32) }] };
  // GitHub's latest release: the newest full release, until a publish makes another one latest.
  let latest = published;
  const writes = [], generated = [];
  const sha = b => crypto.createHash('sha256').update(b).digest('hex');

  function serve(req, url, raw, send) {
    const prefix = '/github/repos/team/sample';
    if (!url.pathname.startsWith(prefix) || req.headers['x-github-api-version'] !== '2026-03-10') return false;
    const route = url.pathname.slice(prefix.length);
    const reply = (value, code = 200, headers) => { send(code, value, headers); return true; };
    // Generating notes saves nothing on GitHub: it is not one of the writes.
    if (req.method === 'POST' && route === '/releases/generate-notes') {
      const data = JSON.parse(raw);
      generated.push(data);
      assert.deepEqual(data, { tag_name: tag, target_commitish: branch });
      return reply({ name: 'v1.4.0', body: "## What's Changed\n* Draft publishing by @mchen in https://github.com/team/sample/pull/7\n\n**Full Changelog**: https://github.com/team/sample/compare/v1.3.0...v1.4.0" });
    }
    if (req.method !== 'GET') writes.push([req.method, route]);
    switch (req.method + ' ' + route) {
      case 'GET ':
        return reply({ id: 17, full_name: 'team/sample', private: false, archived: false });
      case 'GET /git/ref/heads/' + branch:
        return reply({ ref: 'refs/heads/' + branch, object: { type: 'commit', sha: ref } });
      case 'GET /git/ref/tags/' + branch:
        return reply({}, 404);
      case 'GET /git/ref/tags/' + tag:
        return tagHead ? reply({ ref: 'refs/tags/' + tag, object: { type: 'commit', sha: tagHead } }) : reply({}, 404);
      case 'GET /commits/' + head:
        return reply({ sha: head });
      case 'GET /actions/workflows':
        return reply({ workflows: [workflow, { ...workflow, id: 89, state: 'disabled_manually' }] });
      case 'GET /actions/workflows/88':
        return reply(workflow);
      case 'POST /actions/workflows/88/dispatches':
        assert.deepEqual(JSON.parse(raw), { ref: branch, inputs: { architecture: 'arm64', checks: 'followups' } });
        return reply({ workflow_run_id: 123 });
      case 'GET /actions/runs/123':
        return reply({ id: 123, workflow_id: 88, event: 'workflow_dispatch', head_sha: head });
      case 'GET /releases':
        return reply(draft ? [draft, published] : [published]);
      case 'GET /releases/latest':
        return reply(latest);
      case 'POST /releases': {
        const data = JSON.parse(raw);
        assert.deepEqual(data, { tag_name: tag, target_commitish: head, name: title, body: notes, draft: true, prerelease: false, make_latest: 'false' });
        draft = { ...data, id: 42, assets: [], created_at: new Date().toISOString().replace(/\.\d+Z$/, 'Z'), published_at: null, author: { login: 'mchen' },
          html_url: 'https://github.com/team/sample/releases/tag/untagged-42',
          upload_url: 'https://uploads.github.com/repos/team/sample/releases/42/assets{?name,label}' };
        return reply(draft, 201);
      }
      case 'GET /releases/42':
        return reply(draft);
      case 'GET /releases/42/assets':
        return reply(draft.assets);
      case 'POST /releases/42/assets': {
        assert.equal(url.searchParams.get('name'), name);
        assert.equal(req.headers['content-type'], 'application/octet-stream');
        assert.deepEqual(raw, bytes);
        const asset = { id: 78, name, state: 'uploaded', size: bytes.length, download_count: 0, digest: 'sha256:' + sha(raw) };
        draft.assets.push(asset);
        // Hold the response so the test observes the live transfer. The UI
        // must wait for the digest before reporting success.
        completeUpload = () => reply(asset, 201);
        return true;
      }
      case 'PATCH /releases/42':
        // "Make it the latest release" is ticked unless unticked.
        assert.deepEqual(JSON.parse(raw), { draft: false, target_commitish: head, make_latest: 'true' });
        draft.draft = false;
        draft.published_at = new Date().toISOString().replace(/\.\d+Z$/, 'Z');
        draft.html_url = 'https://github.com/team/sample/releases/tag/' + tag;
        tagHead = head;
        latest = draft;
        return reply(draft);
      default:
        throw Error('Unexpected release request ' + req.method + ' ' + route);
    }
  }

  async function exercise({ click, type, until, capture, control, resize, pass, scroll, submitUpload }) {
    const visible = id => until(() => !!control(id), id);
    // The review opens in Rocket's review dialog; its action sits in the footer.
    const confirm = () => until(() => control('delivery-confirm')?.enabled || control('delivery-error'), 'review loaded')
      .then(() => assert(!control('delivery-error'), 'unexpected preview error'));
    const preview = async () => { await click('delivery-preview'); await confirm(); };
    const refused = async count => {
      await visible('delivery-error');
      assert(!control('delivery-confirm'));
      assert.equal(writes.length, count, 'review rejected before a write');
    };
    // Add file opens the picker; the file chosen opens its review.
    const pick = async () => {
      await click('delivery-upload');
      await visible('picker-choose');
      await type('picker-filter', name);
      await visible('picker-row-0');
      await click('picker-row-0');
      await click('picker-choose');
    };
    await resize(1260, 660);
    await click('actions-run-workflow');
    await visible('delivery-workflows');
    await click('delivery-workflows');
    await visible('delivery-workflow-88');
    assert(!control('delivery-workflow-89'));
    await click('delivery-workflow-88');
    await type('delivery-inputs', 'architecture=arm64\nchecks=followups');
    await capture('workflow-fields');
    await preview();
    await capture('workflow-review');
    ref = 'd'.repeat(40);
    await click('delivery-confirm');
    await refused(0);
    ref = head;
    await preview();
    await click('delivery-confirm');
    await visible('delivery-success');
    assert.equal(writes.length, 1);
    pass('Workflow inputs, disabled workflows, changed ref blocked and one confirmed dispatch');

    await click('view-releases');
    await visible('delivery-release-41');
    assert(!control('delivery-upload') && !control('delivery-publish'));
    await capture('releases-first');
    await click('delivery-new');
    await visible('delivery-new-row');
    await type('delivery-tag', tag);
    await click('delivery-generate');
    await until(() => generated.length === 1 && control('delivery-generate'), 'notes generated');
    await capture('release-generated');
    await type('delivery-title', title);
    await type('delivery-notes', notes);
    await capture('release-fields');
    await preview();
    await capture('draft-review');
    await click('dialog-cancel');
    await visible('delivery-tag');
    assert.equal(writes.length, 1);
    await preview();
    await click('delivery-confirm');
    await visible('delivery-release-42');
    await visible('delivery-upload');
    assert.equal(writes.length, 2);
    assert(!control('delivery-new-row'), 'the form closed with Create draft');
    pass('Generate from changes saves nothing; Create pins the branch commit, stays editable until confirmed and selects the draft');

    await pick();
    await confirm();
    await capture('asset-review');
    fs.writeFileSync(file, 'different file');
    await click('delivery-confirm');
    await refused(2);
    fs.writeFileSync(file, bytes);
    await preview();
    await submitUpload();
    try {
      await until(() => completeUpload && control('delivery-transferred'), '100% transfer before verification');
      // The whole file is on GitHub: Stop is gone, and nothing says done yet.
      assert(!control('delivery-stop') && !control('delivery-uploaded') && !control('delivery-confirm'));
      await capture('upload-in-flight');
    } finally {
      completeUpload?.();
    }
    // Done: the row's check mark shows for a few seconds; the file's row stays.
    await until(() => (control('delivery-uploaded') || control('delivery-copy-0')) && !control('delivery-transferred'), 'upload verified');
    assert.equal(writes.length, 3);
    await capture('upload-verified');
    await pick();
    await refused(3);
    await click('dialog-cancel');
    await capture('releases-wide');
    await resize(820, 660);
    if (!control('delivery-publish')) await click('delivery-release-42');
    await capture('releases-compact');
    await click('delivery-back');
    await capture('release-list-compact');
    await click('delivery-release-42');
    pass('Native picker, file drift, binary snapshot, verified digest, overwrite refusal and compact navigation');

    await click('delivery-publish');
    await confirm();
    await capture('publish-compact');
    draft.body = 'Someone else changed the draft.';
    await click('delivery-confirm');
    await refused(3);
    draft.body = notes;
    await resize(1260, 660);
    await preview();
    await capture('publish-wide');
    await click('delivery-confirm');
    await visible('delivery-published');
    await until(() => draft.draft === false && !control('delivery-publish'), 'published release read again');
    assert(!control('delivery-upload') && !control('delivery-publish'));
    assert.deepEqual(writes, [['POST','/actions/workflows/88/dispatches'], ['POST','/releases'], ['POST','/releases/42/assets'], ['PATCH','/releases/42']]);
    await capture('published');
    pass('Changed draft blocks publication; the latest release, ticked by default, publishes once and locks controls');
  }
  return { serve, exercise };
};
