import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { staticServer } from '../scripts/serve.mjs';

test('demo server serves the distribution and rejects escaped paths', async () => {
  const root = await mkdtemp(join(tmpdir(), 'hopon-demo-'));
  await writeFile(join(root, 'demo.html'), '<h1>Demo</h1>');
  const server = staticServer(root);
  // Exercise the real HTTP handler without requiring a listening port in unit tests.
  const request = (url) => new Promise(resolve => {
    server.listeners('request')[0]({ url }, {
      writeHead(status, headers = {}) { this.status = status; this.headers = headers; return this; },
      end(body) { resolve({ status: this.status, headers: this.headers, body: body?.toString() }); },
    });
  });
  try {
    const response = await request('/');
    assert.match(response.headers['Content-Type'], /text\/html/);
    assert.equal(response.body, '<h1>Demo</h1>');
    assert.equal((await request('/missing.js')).status, 404);
    assert.equal((await request('//[')).status, 400);
    assert.equal((await request('/%ZZ')).status, 400);
    assert.equal((await request('/..%2Foutside')).status, 403);
  } finally {
    await rm(root, { recursive: true });
  }
});
