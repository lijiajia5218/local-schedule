import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = path => readFileSync(new URL('../' + path, import.meta.url), 'utf8');
const json = path => JSON.parse(read(path));
const version = json('package.json').version;
const lock = json('package-lock.json');
assert.match(version, /^\d+\.\d+\.\d+$/);
assert.equal(lock.version, version, 'package-lock.json version');
assert.equal(lock.packages[''].version, version, 'npm root version');
assert.equal(json('src-tauri/tauri.conf.json').version, version, 'Tauri version');

const packages = read('Cargo.lock').split('[[package]]');
for (const dir of ['src-tauri', 'crates/schedule-core', 'crates/local-schedule-mcp']) {
  const manifest = read(dir + '/Cargo.toml').split(/^\[/m)[1];
  const name = manifest.match(/^name\s*=\s*"([^"]+)"/m)?.[1];
  assert.ok(name, dir);
  assert.equal(manifest.match(/^version\s*=\s*"([^"]+)"/m)?.[1], version, dir);
  const entry = packages.find(block => block.includes('name = "' + name + '"'));
  assert.equal(entry?.match(/^version = "([^"]+)"/m)?.[1], version, 'Cargo.lock ' + name);
}
if (process.env.GITHUB_REF_TYPE === 'tag') {
  assert.equal(process.env.GITHUB_REF_NAME, 'v' + version, 'release tag');
}
console.log('All package versions match v' + version);
