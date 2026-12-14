'use strict';
const assert = require('node:assert/strict');
const {test} = require('node:test');
const {createHmac, randomBytes} = require('node:crypto');
const fs = require('node:fs');
const net = require('node:net');
const path = require('node:path');
const os = require('node:os');
const {RocketHttpClient} = require('../mcp/mcp-http-client.cjs');

test('the local checker withholds credentials from a replacement listener', async t => {
  const key = randomBytes(32).toString('hex');
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'rocket-proof-'));
  const received = [];
  let replay;
  const server = net.createServer(socket => {
    const index = received.push('') - 1;
    socket.on('data', data => {
      received[index] += data;
      if (received[index].includes('Authorization:')) {
        socket.end('HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok');
      } else if (received[index].endsWith('\r\n\r\n')) {
        const nonce = received[index].match(/^ROCKET-PROBE ([a-f0-9]{64})\r\n\r\n$/)[1];
        replay ??= createHmac('sha256', key)
          .update(['rocket-mcp-server-v1', socket.localPort, socket.remotePort, nonce].join(' ')).digest('hex');
        socket.write(replay);
      }
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => {
    server.close();
    for (const file of ['settings', 'access-token']) fs.unlinkSync(path.join(profile, file));
    fs.rmdirSync(profile);
  });
  fs.writeFileSync(path.join(profile, 'settings'), ['ROCKET-MCP-1', server.address().port, profile].join('\n'));
  fs.writeFileSync(path.join(profile, 'access-token'), key, {mode:0o600});
  const client = new RocketHttpClient(profile);
  try {
    assert.equal((await client.raw('GET', '/health')).text, 'ok');
    await assert.rejects(client.raw('POST', '/shutdown'), /verify/);
    await assert.rejects(client.raw('POST', '/mcp', 'private'), /verify/);
    assert.equal(received.length, 3);
    for (const request of received.slice(1)) assert.match(request, /^ROCKET-PROBE [a-f0-9]{64}\r\n\r\n$/);
  } finally {
    await client.finish();
  }
});
