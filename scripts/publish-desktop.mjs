import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { buildUpdaterManifest } from '../src/core/updaterManifest.js';

const repo = process.env.GITHUB_REPOSITORY;
const sha = process.env.GITHUB_SHA;
assert.ok(repo && sha);
const { version } = JSON.parse(readFileSync('package.json'));
const tag = 'v' + version;
const endpoint = `repos/${repo}/releases`;
const gh = (...args) => execFileSync('gh', args, { encoding: 'utf8' });
const api = (...args) => JSON.parse(gh('api', ...args));
const file = name => 'dist-release/' + name;
const digest = data => 'sha256:' + createHash('sha256').update(data).digest('hex');
const prefix = 'local-schedule_' + version;
const mac = prefix + '_aarch64.app.tar.gz';
const win = prefix + '_x64-setup.exe';
const names = [mac, mac + '.sig', win, win + '.sig', prefix + '_aarch64.dmg'];
const hashes = new Map();
for (const name of names) {
  const data = readFileSync(file(name));
  assert.ok(data.length, 'Empty file: ' + name);
  hashes.set(name, digest(data));
}

const matches = gh('api', endpoint, '--paginate', '--jq',
  `.[] | select(.tag_name == "${tag}") | .id`).trim().split(/\s+/).filter(Boolean);
assert.ok(matches.length <= 1, 'Multiple releases for ' + tag);
const release = matches.length ? api(endpoint + '/' + matches[0]) : api(endpoint,
  '-f', 'tag_name=' + tag, '-f', 'target_commitish=' + sha,
  '-f', 'name=本地日程 ' + tag, '-F', 'draft=true',
  '-f', 'body=请查看更新内容；已安装桌面端的用户可在「设置 → 软件版本与更新」中一键更新。');
const url = endpoint + '/' + release.id;

function checkDraft(current) {
  assert.equal(current.draft, true, 'Refusing to modify a published release');
  assert.equal(current.tag_name, tag);
  assert.equal(current.target_commitish, sha, 'Draft belongs to another commit');
  for (const asset of current.assets) {
    assert.ok(names.includes(asset.name) || asset.name === 'latest.json', 'Unexpected asset: ' + asset.name);
  }
}

checkDraft(release);
const manifest = buildUpdaterManifest({
  repo, tag, release: { ...release, assets: names.map(name => ({ name })) },
  macSig: readFileSync(file(mac + '.sig'), 'utf8'),
  winSig: readFileSync(file(win + '.sig'), 'utf8'),
});
const json = JSON.stringify(manifest, null, 2) + '\n';
writeFileSync(file('latest.json'), json);
hashes.set('latest.json', digest(json));
const changed = [...hashes.keys()].filter(name =>
  !release.assets.some(a => a.name === name && a.state === 'uploaded' && a.digest === hashes.get(name)));
if (changed.length) gh('release', 'upload', tag, ...changed.map(file), '--clobber', '--repo', repo);
const uploaded = api(url);
checkDraft(uploaded);
for (const [name, hash] of hashes) {
  const asset = uploaded.assets.find(a => a.name === name);
  assert.equal(asset?.state, 'uploaded', 'Missing upload: ' + name);
  assert.equal(asset.digest, hash, 'Digest mismatch: ' + name);
}
api(url, '-X', 'PATCH', '-F', 'draft=false', '-F', 'prerelease=false', '-f', 'make_latest=true');

const live = `https://github.com/${repo}/releases/latest/download/latest.json`;
for (let attempt = 1; attempt <= 6; attempt++) {
  try {
    const response = await fetch(live, { signal: AbortSignal.timeout(15000) });
    assert.ok(response.ok, 'HTTP ' + response.status);
    assert.equal(digest(await response.bytes()), hashes.get('latest.json'), 'Live manifest mismatch');
    console.log('Verified live release ' + tag);
    break;
  } catch (error) {
    if (attempt === 6) throw error;
    await new Promise(resolve => setTimeout(resolve, 5000));
  }
}
