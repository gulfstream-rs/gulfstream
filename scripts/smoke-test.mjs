#!/usr/bin/env node
// Checks a running server from outside, the way a client uses it:
//
//   node scripts/smoke-test.mjs http://localhost:8080 video.mp4
//
// Set GULFSTREAM_ADMIN_TOKEN when registration needs a token. The test creates
// one account and removes the videos it uploaded.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { openAsBlob } from 'node:fs';
import { basename } from 'node:path';
import { parseArgs } from 'node:util';

const { positionals } = parseArgs({ allowPositionals: true });
if (positionals.length !== 2) {
  console.error('usage: node scripts/smoke-test.mjs SERVER_URL VIDEO_FILE');
  process.exit(2);
}
const [server, video] = positionals;
const POLL_MS = 1000;
const PROCESSING_TIMEOUT_MS = 10 * 60_000;
const WATCH_MS = 3000;

/** Routes and header names of this server, taken from its OpenAPI document. */
const document = await (await fetch(new URL('/openapi.yaml', server))).text();
const api = document.match(/^ {2}(\S+)\/accounts:$/m)?.[1];
assert.ok(api, 'the server publishes its OpenAPI document');
const registrationHeader = document.match(/operationId: registerAccount[\s\S]*?- name: "?([\w-]+)"?/)[1];

let authorization = null;

async function call(method, path, { json, body, headers = {}, expected = 200 } = {}) {
  const response = await fetch(new URL(path, server), {
    method,
    redirect: 'manual',
    headers: { ...(authorization && { authorization }), ...(json && { 'content-type': 'application/json' }), ...headers },
    body: json ? JSON.stringify(json) : body,
  });
  const text = await response.text();
  assert.equal(response.status, expected, `${method} ${path} answered ${response.status}: ${text.slice(0, 500)}`);
  const type = response.headers.get('content-type') ?? '';
  return { headers: response.headers, body: type.includes('json') ? JSON.parse(text) : text };
}

async function step(name, action) {
  const result = await action();
  console.log(`ok  ${name}`);
  return result;
}

const pause = (milliseconds) => new Promise((resolve) => { setTimeout(resolve, milliseconds); });

await step('errors have a code and a request ID', async () => {
  const { body, headers } = await call('GET', `${api}/account`, { expected: 401 });
  assert.equal(body.error.code, 'unauthorized');
  assert.equal(body.error.request_id, headers.get('x-request-id'));
});

const credentials = { email: `smoke-${randomUUID()}@example.com`, password: randomUUID() };
await step('register, sign in and create an API key', async () => {
  const token = process.env.GULFSTREAM_ADMIN_TOKEN;
  await call('POST', `${api}/accounts`, { json: { ...credentials, display_name: 'Smoke test' }, headers: token ? { [registrationHeader]: token } : {}, expected: 201 });
  const login = await call('POST', `${api}/auth/login`, { json: credentials });
  const csrfHeader = document.match(/CsrfHeader:\s+name: "?([\w-]+)"?/)[1];
  const cookie = login.headers.getSetCookie().map((value) => value.split(';')[0]).join('; ');
  await call('POST', `${api}/account/api-keys`, { json: { name: 'smoke' }, headers: { cookie }, expected: 403 });
  const key = await call('POST', `${api}/account/api-keys`, { json: { name: 'smoke' }, headers: { cookie, [csrfHeader]: login.body.csrf_token }, expected: 201 });
  authorization = `Bearer ${key.body.api_key}`;
});

const id = await step('upload once, even when repeated', async () => {
  const headers = { 'idempotency-key': randomUUID() };
  const send = async () => {
    const body = new FormData();
    body.set('title', 'Smoke test');
    body.set('visibility', 'private');
    body.set('file', await openAsBlob(video, { type: 'video/mp4' }), basename(video));
    return (await call('POST', `${api}/media`, { body, headers, expected: 202 })).body.id;
  };
  const first = await send();
  assert.equal(await send(), first);
  return first;
});

const media = await step('process the video', async () => {
  const deadline = Date.now() + PROCESSING_TIMEOUT_MS;
  for (;;) {
    const { body } = await call('GET', `${api}/media/${id}`);
    if (body.status === 'ready') return body;
    assert.notEqual(body.status, 'failed', body.error_message);
    assert.ok(Date.now() < deadline, 'processing took too long');
    await pause(POLL_MS);
  }
});
assert.ok(media.variants.length > 0, 'at least one quality exists');

const watch = new URL(media.watch_url).pathname;
await step('keep private videos private and open a temporary link', async () => {
  const owner = authorization;
  authorization = null;
  await call('GET', watch, { expected: 401 });
  authorization = owner;
  const token = await call('POST', `${api}/media/${id}/playback-tokens`);
  authorization = null;
  const link = new URL(token.body.watch_url);
  const redirect = await call('GET', link.pathname + link.search, { expected: 303 });
  assert.ok(!redirect.headers.get('location').includes('token='), 'the token leaves the address');
  const cookie = redirect.headers.getSetCookie().map((value) => value.split(';')[0]).join('; ');
  await call('GET', watch, { headers: { cookie } });
  authorization = owner;
});

await step('play and count a public view', async () => {
  await call('PATCH', `${api}/media/${id}`, { json: { visibility: 'public' } });
  const owner = authorization;
  authorization = null;
  const page = await call('GET', watch);
  const player = JSON.parse(page.body.match(/id="player-config">([\s\S]*?)<\/script>/)[1]);
  const master = (await call('GET', player.source.url)).body;
  const variantPath = new URL(master.split('\n').find((line) => line && !line.startsWith('#')), new URL(player.source.url, server));
  const variant = (await call('GET', variantPath)).body;
  const segment = new URL(variant.split('\n').find((line) => line && !line.startsWith('#')), variantPath);
  await call('GET', segment, { headers: { range: 'bytes=0-99' }, expected: 206 });

  const event = (json) => call('POST', player.event_url, { json, expected: 204 });
  await event({ kind: 'play', position_ms: 0, watched_delta_ms: 0 });
  await pause(WATCH_MS);
  await event({ kind: 'heartbeat', position_ms: WATCH_MS, watched_delta_ms: WATCH_MS });
  authorization = owner;
  const { totals } = (await call('GET', `${api}/analytics/summary?media_id=${id}`)).body;
  assert.equal(totals.views, 1);
  assert.equal(totals.unique_viewers, 1);
  assert.ok(totals.watch_time_ms > 0 && totals.watch_time_ms <= WATCH_MS);
});

await step('delete the video and sign the key out', async () => {
  await call('DELETE', `${api}/media/${id}`, { expected: 202 });
  await call('GET', `${api}/media/${id}`, { expected: 404 });
  const keys = (await call('GET', `${api}/account/api-keys`)).body;
  await call('DELETE', `${api}/account/api-keys/${keys[0].id}`, { expected: 204 });
  await call('GET', `${api}/account`, { expected: 401 });
});

console.log('the server works');
