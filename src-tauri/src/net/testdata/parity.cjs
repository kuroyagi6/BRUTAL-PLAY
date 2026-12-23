#!/usr/bin/env node
// Parity oracle for the [net] port. Replays the two tables the Rust tests use
// (icy_scenarios.json, http_get_cases.json) against the ORIGINAL Electron code,
// so the JS stays the source of truth while electron/ still exists.
//
//   node src-tauri/src/net/testdata/parity.cjs            fast cases only
//   node src-tauri/src/net/testdata/parity.cjs --slow     + the 8 s timeout cases
//   node src-tauri/src/net/testdata/parity.cjs --only chunked
//
// No internet: ICY scenarios run against local TCP fixtures on 127.0.0.1, and
// httpGet cases stub global fetch. The stub still builds a real undici Request,
// so URL-credential and header validation are the genuine Node behaviour.
'use strict';

const net = require('net');
const path = require('path');

const root = path.resolve(__dirname, '../../../..');
const { fetchIcyNowPlaying } = require(path.join(root, 'electron/icyMetadata.cjs'));
const { httpGetJson } = require(path.join(root, 'electron/httpGet.cjs'));
const scenarios = require('./icy_scenarios.json');
const cases = require('./http_get_cases.json');

const args = process.argv.slice(2);
const SLOW = args.includes('--slow');
const ONLY = args.includes('--only') ? args[args.indexOf('--only') + 1] : null;
const T = 8000; // icyMetadata.cjs CONNECT_TIMEOUT_MS; "sleepT" steps are fractions of it

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function subst(s, ctx) {
  return s
    .replaceAll('{origin}', ctx.origin)
    .replaceAll('{hostport}', ctx.hostport)
    .replaceAll('{port}', String(ctx.port))
    .replace(/\{pad(\d+)\}/g, (_, n) => 'x'.repeat(Number(n)));
}

function substDeep(v, ctx) {
  if (typeof v === 'string') return subst(v, ctx);
  if (Array.isArray(v)) return v.map((x) => substDeep(x, ctx));
  if (v && typeof v === 'object') {
    const o = {};
    for (const k of Object.keys(v)) o[k] = substDeep(v[k], ctx);
    return o;
  }
  return v;
}

function stepBytes(st, ctx) {
  if (st.text != null) {
    let b = Buffer.from(subst(st.text, ctx), 'utf8');
    if (st.padTo && b.length < st.padTo) b = Buffer.concat([b, Buffer.alloc(st.padTo - b.length)]);
    return b;
  }
  if (st.fill != null) return Buffer.alloc(st.fill, st.byte ?? 0x41);
  if (st.metaLen != null) return Buffer.from([st.metaLen]);
  if (st.hex != null) return Buffer.from(st.hex, 'hex');
  throw new Error('unknown step ' + JSON.stringify(st));
}

const write = (sock, buf) =>
  new Promise((res, rej) => sock.write(buf, (e) => (e ? rej(e) : res())));

async function runSteps(sock, steps, ctx) {
  try {
    for (const st of steps) {
      if (sock.destroyed) return;
      if (st.sleep != null) await sleep(st.sleep);
      else if (st.sleepT != null) await sleep(st.sleepT * T);
      else if (st.hang) return; // leave it open; the client or teardown closes it
      else if (st.reset) return void sock.resetAndDestroy();
      else if (st.trickle != null) {
        for (const b of Buffer.from(subst(st.trickle, ctx), 'utf8')) {
          await write(sock, Buffer.from([b]));
          await sleep(st.ms ?? 1);
        }
      } else await write(sock, stepBytes(st, ctx));
    }
    sock.end();
  } catch {
    sock.destroy();
  }
}

function serve(routes) {
  const requests = [];
  const sockets = new Set();
  const ctx = {};
  const server = net.createServer((sock) => {
    sockets.add(sock);
    sock.on('close', () => sockets.delete(sock));
    sock.on('error', () => {});
    let head = Buffer.alloc(0);
    const onData = (d) => {
      head = Buffer.concat([head, d]);
      const end = head.indexOf('\r\n\r\n');
      if (end < 0) return;
      sock.off('data', onData);
      const raw = head.subarray(0, end + 4).toString('latin1');
      requests.push(raw);
      const target = raw.split('\r\n')[0].split(' ')[1] || '/';
      const steps = routes[target.split('?')[0]] || [
        { text: 'HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n' },
      ];
      runSteps(sock, steps, ctx);
    };
    sock.on('data', onData);
  });
  return new Promise((resolve) =>
    server.listen(0, '127.0.0.1', () => {
      ctx.port = server.address().port;
      ctx.hostport = `127.0.0.1:${ctx.port}`;
      ctx.origin = `http://${ctx.hostport}`;
      resolve({
        ctx,
        requests,
        close() {
          for (const s of sockets) s.destroy();
          server.close();
        },
      });
    })
  );
}

async function runIcy() {
  let fails = 0;
  for (const sc of scenarios) {
    if (ONLY && sc.name !== ONLY) continue;
    if (sc.slow && !SLOW && !ONLY) continue;
    const srv = await serve(sc.routes);
    const { ctx } = srv;
    const rawUrl = sc.url ?? '/stream';
    const url = rawUrl.startsWith('/') ? ctx.origin + rawUrl : subst(rawUrl, ctx);
    const t0 = Date.now();
    const actual = await fetchIcyNowPlaying(url);
    const ms = Date.now() - t0;
    srv.close();

    const problems = [];
    if (sc.expect === '?') problems.push('expect? ' + JSON.stringify(actual));
    else if (JSON.stringify(actual) !== JSON.stringify(substDeep(sc.expect, ctx)))
      problems.push('got ' + JSON.stringify(actual));
    if (sc.expectRequest !== undefined) {
      const req = srv.requests[0] ?? null;
      if (sc.expectRequest === '?') problems.push('expectRequest? ' + JSON.stringify(req));
      else if (req !== subst(sc.expectRequest, ctx)) problems.push('request ' + JSON.stringify(req));
    }
    if (problems.length) fails++;
    console.log(`${problems.length ? 'FAIL' : 'ok  '} icy ${sc.name} (${ms} ms) ${problems.join(' | ')}`);
  }
  return fails;
}

async function runHttpGet() {
  const calls = [];
  globalThis.fetch = async (input, init) => {
    const req = new Request(input, init); // real undici validation
    calls.push({ url: req.url, headers: Object.fromEntries(req.headers) });
    throw new Error('STUB: no network in parity runs');
  };
  let fails = 0;
  for (const c of cases) {
    if (ONLY) continue;
    const before = calls.length;
    let actual;
    try {
      await (c.opts === undefined ? httpGetJson(c.url) : httpGetJson(c.url, c.opts));
      actual = { resolved: true };
    } catch (e) {
      actual = calls.length > before ? { fetch: calls[calls.length - 1] } : { error: e.message };
    }
    const want = c.fetch ? { fetch: c.fetch } : { error: c.jsError ?? c.error };
    const ok = JSON.stringify(actual) === JSON.stringify(want);
    if (!ok) fails++;
    console.log(`${ok ? 'ok  ' : 'FAIL'} http ${JSON.stringify(c.url)}${ok ? '' : ' got ' + JSON.stringify(actual)}`);
  }
  return fails;
}

(async () => {
  const fails = (await runIcy()) + (await runHttpGet());
  console.log(fails ? `${fails} mismatch(es)` : 'all match');
  process.exit(fails ? 1 : 0);
})();
