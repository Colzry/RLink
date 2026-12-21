import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

export function packages(version) {
  const stem = 'RLink-' + version;
  return {
    'Windows-x64': ['RLink.exe', stem + '-x64-setup.exe', stem + '-x64.msi'],
    'Linux-x64': [stem + '-linux-amd64.deb', stem + '-linux-x86_64.rpm', stem + '-linux-x86_64.AppImage'],
    'macOS-Intel': [stem + '-macos-x86_64.dmg'],
    'macOS-Apple-Silicon': [stem + '-macos-arm64.dmg'],
  };
}

export function collect(version, root) {
  const files = [];
  for (const [platform, names] of Object.entries(packages(version))) {
    const dir = root + '/RLink-' + platform + '/';
    const sums = readFileSync(dir + 'SHA256SUMS', 'utf8').split(/\r?\n/);
    for (const name of names) {
      const data = readFileSync(dir + name);
      const hash = createHash('sha256').update(data).digest('hex');
      // GNU checksum files mark text with a space and binary files with '*'.
      if (!data.length || !(sums.includes(hash + '  ' + name) || sums.includes(hash + ' *' + name)))
        throw Error('Invalid checksum for ' + name);
      files.push({ name, data, digest: 'sha256:' + hash });
    }
  }
  return files;
}

function verify(asset, file) {
  if (!asset || asset.state !== 'uploaded' || asset.digest !== file.digest || asset.size !== file.data.length)
    throw Error('Upload verification failed for ' + file.name);
}

// Keep the previous assets until all replacements have been verified.
export async function replace(api, release, files, notes, run) {
  const url = '/releases/' + release.id;
  const rename = (id, name) => api('/releases/assets/' + id, 'PATCH', { name });
  const remove = id => api('/releases/assets/' + id, 'DELETE');
  const staged = [], undo = [], backups = [];
  try {
    for (const file of files) {
      const old = release.assets.find(a => a.name === file.name);
      if (old?.digest === file.digest && old.state === 'uploaded') continue;
      const temp = 'pending-' + run + '-' + file.name;
      const asset = await api(url + '/assets?name=' + encodeURIComponent(temp), 'POST', file.data);
      undo.push(() => remove(asset.id));
      verify(asset, file);
      staged.push({ file, old, temp, asset });
    }
    for (const { file, old, temp, asset } of staged) {
      if (old) {
        await rename(old.id, 'previous-' + run + '-' + file.name);
        backups.push(old.id);
        undo.push(() => rename(old.id, file.name));
      }
      await rename(asset.id, file.name);
      undo.push(() => rename(asset.id, temp));
    }
    const current = await api(url);
    for (const file of files)
      verify(current.assets.find(a => a.name === file.name), file);
    await api(url, 'PATCH', { body: notes, draft: false });
  } catch (error) {
    for (const rollback of undo.reverse()) {
      try { await rollback(); } catch (e) { console.error('Rollback failed', e.message); }
    }
    throw error;
  }
  for (const id of backups) await remove(id);
}

async function main() {
  const { GITHUB_REF_NAME: tag, GITHUB_REPOSITORY: repo, GITHUB_SHA: sha,
    GH_TOKEN, GITHUB_RUN_ID, GITHUB_RUN_ATTEMPT } = process.env;
  const version = readFileSync('Cargo.toml', 'utf8').match(/^version = "([\d.]+)"$/m)[1];
  if (tag !== 'v' + version || process.env.GITHUB_REF_TYPE !== 'tag') throw Error('Tag must match Cargo.toml');
  const files = collect(version, 'packages');
  const path = 'docs/releases/' + tag + '.md';
  const body = existsSync(path) ? readFileSync(path, 'utf8') :
    '## 简体中文\n\nRLink ' + tag + ' 适用于 Windows、Linux 和 macOS。\n\n## English\n\nRLink ' + tag + ' is available for Windows, Linux and macOS.';
  const notes = body.trim() + '\n\n## SHA-256\n\n' + files.map(f => '    ' + f.digest.slice(7) + '  ' + f.name).join('\n');
  if (process.argv.includes('--check')) return console.log('Validated', files.map(f => f.name));
  async function api(path, method = 'GET', payload) {
    const binary = Buffer.isBuffer(payload);
    const host = binary ? 'uploads.github.com' : 'api.github.com';
    const result = await fetch('https://' + host + '/repos/' + repo + path, {
      method, headers: { Authorization: 'Bearer ' + GH_TOKEN, 'User-Agent': 'RLink-release',
        'Content-Type': binary ? 'application/octet-stream' : 'application/json' },
      body: binary ? payload : JSON.stringify(payload),
    });
    if (!result.ok) {
      const err = Error(method + ' ' + path + ' ' + result.status + ': ' + (await result.text()).slice(0, 500));
      err.status = result.status;
      throw err;
    }
    return result.status === 204 ? null : result.json();
  }
  const commit = await api('/commits/refs/tags/' + tag);
  if (commit.sha !== sha) throw Error('Tag moved during build');
  let release;
  try {
    release = await api('/releases/tags/' + tag);
  } catch (e) {
    if (e.status !== 404) throw e;
    release = (await api('/releases')).find(r => r.tag_name === tag && r.draft);
    release ??= await api('/releases', 'POST', { tag_name: tag, name: 'RLink ' + tag, draft: true });
  }
  if (release.immutable) throw Error('Release is immutable');
  await replace(api, release, files, notes, GITHUB_RUN_ID + '-' + GITHUB_RUN_ATTEMPT);
  console.log('Published', release.html_url);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch(error => { console.error('::error::' + error.message); process.exitCode = 1; });
}
