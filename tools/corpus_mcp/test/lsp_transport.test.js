import { test, before, after, describe } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// End-to-end drive of the LSP over its real stdio transport (JSON-RPC with Content-Length
// framing). Covers the full capability surface against the real shipped Lua corpus. The pure
// handlers are already covered by lsp_smoke.test.js; this test specifically guards the
// transport layer — the thing that broke when `createConnection` was missing its stream
// arguments.

const here = path.dirname(fileURLToPath(import.meta.url));
const CORPUS_MCP = path.resolve(here, '..');
const REPO = path.resolve(CORPUS_MCP, '..', '..');
const SERVER = path.join(CORPUS_MCP, 'src', 'lsp_server.js');
// Two scripts of the git-tracked decompiled LuaScripts.luap corpus; expected answers were read
// from the handlers over that corpus on 2026-11-05.
const ATTACK = path.join(REPO, 'docs/saboteur-luacd/src/Experimental/AttackAction.lua');
const MISSION = path.join(REPO, 'docs/saboteur-luacd/src/Missions/Act_1_ConnectToBar.lua');

describe('LSP transport (real stdio)', () => {
  let child, buf, pending, notifications, nextId, onNotify;

  function send(obj) {
    const body = Buffer.from(JSON.stringify(obj), 'utf8');
    child.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
    child.stdin.write(body);
  }
  function request(method, params) {
    const id = nextId++;
    send({ jsonrpc: '2.0', id, method, params });
    return new Promise((resolve, reject) => { pending.set(id, { resolve, reject }); });
  }
  function notify(method, params) { send({ jsonrpc: '2.0', method, params }); }

  function waitFor(predicate, timeoutMs = 8000) {
    const existing = notifications.find(predicate);
    if (existing) return Promise.resolve(existing);
    return new Promise((resolve, reject) => {
      const t = setTimeout(() => { onNotify = null; reject(new Error('timeout waiting for notification')); }, timeoutMs);
      onNotify = (msg) => {
        if (predicate(msg)) { clearTimeout(t); onNotify = null; resolve(msg); }
      };
    });
  }

  before(() => {
    buf = Buffer.alloc(0);
    pending = new Map();
    notifications = [];
    nextId = 1;
    onNotify = null;
    child = spawn(process.execPath, [SERVER], {
      cwd: CORPUS_MCP,
      stdio: ['pipe', 'pipe', 'pipe'],
      env: { ...process.env, CORPUS_REPO_ROOT: REPO },
    });
    child.stderr.on('data', () => {}); // swallow the "serving on stdio" line
    child.stdout.on('data', (chunk) => {
      buf = Buffer.concat([buf, chunk]);
      for (;;) {
        const headerEnd = buf.indexOf('\r\n\r\n');
        if (headerEnd === -1) return;
        const header = buf.slice(0, headerEnd).toString('ascii');
        const m = header.match(/Content-Length:\s*(\d+)/i);
        if (!m) throw new Error(`bad LSP header: ${header}`);
        const len = parseInt(m[1], 10);
        const bodyStart = headerEnd + 4;
        if (buf.length < bodyStart + len) return;
        const body = buf.slice(bodyStart, bodyStart + len).toString('utf8');
        buf = buf.slice(bodyStart + len);
        const msg = JSON.parse(body);
        if (msg.id !== undefined && pending.has(msg.id)) {
          const { resolve, reject } = pending.get(msg.id);
          pending.delete(msg.id);
          if (msg.error) reject(new Error(JSON.stringify(msg.error)));
          else resolve(msg.result);
        } else {
          notifications.push(msg);
          if (onNotify) onNotify(msg);
        }
      }
    });
  });

  after(() => {
    try { child.kill(); } catch { /* already gone */ }
  });

  test('initialize advertises the full capability surface', async () => {
    const init = await request('initialize', { processId: process.pid, rootUri: `file:///${REPO.replace(/\\/g, '/')}`, capabilities: {} });
    assert.ok(init.capabilities.hoverProvider);
    assert.ok(init.capabilities.definitionProvider);
    assert.ok(init.capabilities.referencesProvider);
    assert.ok(init.capabilities.workspaceSymbolProvider);
    notify('initialized', {});
  });

  test('the shipped scripts are present', () => {
    for (const f of [ATTACK, MISSION]) assert.ok(fs.existsSync(f), `${f} is missing — it is part of the git-tracked decompiled LuaScripts.luap corpus`);
  });

  test('didOpen on a shipped script publishes 0 diagnostics', async () => {
    const text = fs.readFileSync(ATTACK, 'utf8');
    const uri = `file:///${ATTACK.replace(/\\/g, '/')}`;
    notify('textDocument/didOpen', { textDocument: { uri, languageId: 'lua', version: 1, text } });
    const diag = await waitFor((m) => m.method === 'textDocument/publishDiagnostics' && m.params.uri === uri);
    assert.equal(diag.params.diagnostics.length, 0);
  });

  test('hover + definition on a class, references on a self-call, over the real corpus', async () => {
    const text = fs.readFileSync(ATTACK, 'utf8');
    const uri = `file:///${ATTACK.replace(/\\/g, '/')}`;
    const lines = text.split(/\r?\n/);
    const hoverLineIdx = lines.findIndex((l) => l.startsWith('function AttackAction:'));
    const hoverCol = lines[hoverLineIdx].indexOf('AttackAction') + 2;

    const hover = await request('textDocument/hover', { textDocument: { uri }, position: { line: hoverLineIdx, character: hoverCol } });
    assert.ok(hover?.contents?.value?.includes('AttackAction'));

    const defs = await request('textDocument/definition', { textDocument: { uri }, position: { line: hoverLineIdx, character: hoverCol } });
    assert.ok(Array.isArray(defs) && defs.length === 1);
    assert.match(defs[0].uri, /AttackAction\.lua$/);

    const mText = fs.readFileSync(MISSION, 'utf8');
    const mUri = `file:///${MISSION.replace(/\\/g, '/')}`;
    const mLines = mText.split(/\r?\n/);
    notify('textDocument/didOpen', { textDocument: { uri: mUri, languageId: 'lua', version: 1, text: mText } });
    await waitFor((m) => m.method === 'textDocument/publishDiagnostics' && m.params.uri === mUri);
    const refLineIdx = mLines.findIndex((l) => l.includes('self:CreateTask('));
    assert.ok(refLineIdx >= 0, 'Act_1_ConnectToBar.lua calls self:CreateTask');
    const refCol = mLines[refLineIdx].indexOf('CreateTask') + 2;
    const refs = await request('textDocument/references', { textDocument: { uri: mUri }, position: { line: refLineIdx, character: refCol }, context: { includeDeclaration: false } });
    assert.ok(Array.isArray(refs) && refs.length >= 10, `expected ≥10 refs, got ${refs?.length}`);
  });

  test('workspace/symbol query returns real matches', async () => {
    const syms = await request('workspace/symbol', { query: 'Action' });
    assert.ok(Array.isArray(syms) && syms.some((s) => s.name === 'AttackAction'), `expected AttackAction among ${JSON.stringify(syms?.map((s) => s.name))}`);
  });

  test('shutdown + exit closes cleanly', async () => {
    await request('shutdown', null);
    notify('exit', null);
    await new Promise((resolve) => setTimeout(resolve, 200));
  });
});
