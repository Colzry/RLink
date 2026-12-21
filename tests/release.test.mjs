import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { collect, packages, replace } from '../scripts/release.mjs';

function setup(t, fail) {
  const dir = mkdtempSync(join(tmpdir(), 'rlink-release-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [platform, names] of Object.entries(packages('0.1.0'))) {
    const path = join(dir, 'RLink-' + platform);
    mkdirSync(path);
    const lines = names.map(name => {
      writeFileSync(join(path, name), name);
      const marker = platform === 'Windows-x64' ? ' *' : '  ';
      return createHash('sha256').update(name).digest('hex') + marker + name;
    });
    writeFileSync(join(path, 'SHA256SUMS'), lines.join('\r\n'));
  }
  const files = collect('0.1.0', dir);
  assert.equal(files.length, 8);
  const state = { id: 1, body: 'old', assets: [{ name: 'RLink.exe', id: 1 }, { name: 'other', id: 2 }] };
  let next = 3;
  async function api(path, method, body) {
    if (fail?.(path, method, body)) throw Error('injected failure');
    if (!method) return structuredClone(state);
    if (method === 'POST') {
      const name = path.split('=')[1];
      const asset = { name, id: next++, state: 'uploaded', size: body.length,
        digest: 'sha256:' + createHash('sha256').update(body).digest('hex') };
      state.assets.push(asset);
      return structuredClone(asset);
    }
    if (path === '/releases/1') return Object.assign(state, body);
    const id = Number(path.split('/').at(-1));
    if (method === 'DELETE') state.assets = state.assets.filter(a => a.id !== id);
    else {
      assert(!state.assets.some(a => a.name === body.name));
      Object.assign(state.assets.find(a => a.id === id), body);
    }
  }
  return { state, dir, run: () => replace(api, structuredClone(state), files, 'new', '1') };
}

test('publishes eight files, preserves other assets and allows reruns', async t => {
  const { state, run } = setup(t);
  await run();
  assert.equal(state.body, 'new');
  assert.equal(state.assets.length, 9);
  assert(state.assets.some(a => a.name === 'other'));
  const before = structuredClone(state);
  await run();
  assert.deepEqual(state, before);
});

test('rejects a modified binary before upload', t => {
  const { dir } = setup(t);
  writeFileSync(join(dir, 'RLink-Windows-x64/RLink.exe'), 'modified');
  assert.throws(() => collect('0.1.0', dir), /checksum/);
});

for (const stage of ['upload', 'swap', 'notes']) {
  test('restores previous files after a failure during ' + stage, async t => {
    const { state, run } = setup(t, (path, method, body) => {
      if (stage === 'upload') return method === 'POST' && path.endsWith('.rpm');
      if (stage === 'swap') return method === 'PATCH' && body.name?.endsWith('.msi');
      return method === 'PATCH' && path === '/releases/1';
    });
    const before = structuredClone(state);
    await assert.rejects(run, /injected failure/);
    assert.deepEqual(state, before);
  });
}
