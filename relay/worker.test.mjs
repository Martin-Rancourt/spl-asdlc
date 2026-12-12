import { test } from 'node:test';
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import worker, { WakeQueue, verify } from './worker.mjs';
globalThis.crypto ??= webcrypto;
// The Workers runtime's WebSocket pair and 101 responses, which Node lacks.
class FakeSocket {
  constructor() { this.sent = []; this.open = true; }
  send(text) { if (!this.open) throw new Error('closed'); this.sent.push(JSON.parse(text)); }
  close() { this.open = false; }
}
globalThis.WebSocketPair = class { constructor() { return { 0: new FakeSocket(), 1: new FakeSocket() }; } };
const NodeResponse = Response;
globalThis.Response = class extends NodeResponse {
  constructor(body, init = {}) {
    super(body, init.status === 101 ? { ...init, status: 200 } : init);
    if (init.status === 101) { Object.defineProperty(this, 'status', { value: 101 }); this.webSocket = init.webSocket; }
  }
};
const enc = new TextEncoder();
async function signed(body, secret = 'test-webhook-secret') {
  const key = await crypto.subtle.importKey('raw', enc.encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return 'sha256=' + Buffer.from(await crypto.subtle.sign('HMAC', key, enc.encode(body))).toString('hex');
}
function fixture() {
  const values = new Map();
  const storage = { get: async k => values.get(k), put: async (k, v) => values.set(k, v), delete: async k => values.delete(k), transaction: async fn => fn(storage) };
  const sockets = [];
  const ctx = { storage, acceptWebSocket: s => sockets.push(s), getWebSockets: () => sockets.filter(s => s.open) };
  const object = new WakeQueue(ctx);
  const env = { REPOSITORIES: 'example-org/acme', WEBHOOK_SECRET: 'test-webhook-secret', PULL_TOKEN: 'test-pull-token', QUEUE: { idFromName: n => n, get: () => object } };
  const get = (path, token = env.PULL_TOKEN, upgrade = path.startsWith('/events')) => worker.fetch(new Request('https://relay.example.org' + path, { headers: { Authorization: `Bearer ${token}`, ...(upgrade ? { Upgrade: 'websocket' } : {}) } }), env);
  const post = async (payload, kind = 'push', signature) => {
    const body = JSON.stringify(payload);
    return worker.fetch(new Request('https://relay.example.org/webhook', { method: 'POST', body, headers: { 'X-GitHub-Event': kind, 'X-Hub-Signature-256': signature ?? await signed(body) } }), env);
  };
  return { storage, env, get, post, sockets, ctx };
}

test('signature is bound to raw bytes and secret', async () => {
  const sig = await signed('body');
  assert(await verify(enc.encode('body'), sig, 'test-webhook-secret'));
  assert(!await verify(enc.encode('Body'), sig, 'test-webhook-secret'));
  assert(!await verify(enc.encode('body'), sig, 'wrong'));
  assert(!await verify(enc.encode('body'), null, 'test-webhook-secret'));
});
test('signed events coalesce, retain only hints, and a connection consumes', async () => {
  const f = fixture();
  for (let i = 0; i < 3; i++) assert.equal((await f.post({ repository: { full_name: 'Example-Org/Acme' }, secret_payload: 'discard' })).status, 202);
  assert.equal((await f.get('/health')).status, 200);
  const first = await f.get('/events?repository=example-org/acme');
  assert.equal(first.status, 101);
  assert.deepEqual(f.sockets[0].sent, [[{ repository: 'example-org/acme', kind: 'push' }]]);
  f.sockets[0].close();
  await f.get('/events?repository=example-org/acme');
  assert.deepEqual(f.sockets[1].sent, [], 'the hint was consumed');
});
test('rejects unsigned webhooks and unauthorized or foreign pulls', async () => {
  const f = fixture();
  assert.equal((await f.post({}, 'push', 'bad')).status, 401);
  assert.equal((await f.get('/events?repository=example-org/acme', 'bad')).status, 401);
  assert.equal((await f.get('/health', 'bad')).status, 401);
  assert.equal((await f.get('/health?repository=foreign/repo')).status, 403);
  assert.equal((await f.get('/events?repository=foreign/repo')).status, 403);
  await f.post({ repository: { full_name: 'foreign/repo' } });
  await f.post({ repository: { full_name: 'example-org/acme' } }, 'unknown');
  await f.get('/events?repository=example-org/acme');
  assert.deepEqual(f.sockets[0].sent, []);
});
test('a plain HTTP read is refused: nothing may hold a billed request open', async () => {
  const f = fixture();
  await f.post({ repository: { full_name: 'example-org/acme' } });
  assert.equal((await f.get('/events?repository=example-org/acme&wait=25', f.env.PULL_TOKEN, false)).status, 426);
  assert.equal(f.sockets.length, 0);
  await f.get('/events?repository=example-org/acme');
  assert.equal(f.sockets[0].sent.length, 1, 'the refused read consumed nothing');
});
test('a connected consumer is woken at once by a signed event', async () => {
  const f = fixture();
  await f.get('/events?repository=example-org/acme');
  await f.get('/events?repository=example-org/acme');
  assert.deepEqual(f.sockets.map(s => s.sent.length), [0, 0]);
  await f.post({ repository: { full_name: 'example-org/acme' } });
  assert.deepEqual(f.sockets.map(s => s.sent.length), [1, 1], 'every consumer hears it');
  await f.post({ repository: { full_name: 'example-org/acme' }, }, 'pull_request');
  assert.deepEqual(f.sockets[0].sent[1], [{ repository: 'example-org/acme', kind: 'pull_request' }]);
  assert.equal(await f.storage.get('pending'), undefined, 'delivered hints are not kept');
});
test('a hint is kept while no consumer is connected, and survives object recreation', async () => {
  const f = fixture();
  f.sockets.push(Object.assign(new FakeSocket(), { open: false }));
  await f.post({ repository: { full_name: 'example-org/acme' } });
  const restarted = new WakeQueue(f.ctx);
  assert.equal((await restarted.fetch(new Request('https://queue.internal/events', { headers: { Upgrade: 'websocket' } }))).status, 101);
  assert.equal(f.sockets.at(-1).sent.length, 1);
});
test('an object that cannot run answers 503, not an exception', async () => {
  const f = fixture();
  f.env.QUEUE.get = () => ({ fetch: async () => { throw new Error('Exceeded allowed duration in Durable Objects free tier.'); } });
  assert.equal((await f.get('/health')).status, 503);
  assert.equal((await f.get('/events?repository=example-org/acme')).status, 503);
  assert.equal((await f.post({ repository: { full_name: 'example-org/acme' } })).status, 503);
});
test('health is read only and oversized bodies are rejected', async () => {
  const f = fixture();
  assert.equal((await f.post({ padding: 'x'.repeat(1024 * 1024) })).status, 413);
  await f.get('/events?repository=example-org/acme');
  assert.deepEqual(f.sockets[0].sent, []);
});
