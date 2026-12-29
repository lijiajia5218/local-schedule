import { createHash } from 'node:crypto';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const files = new Map();
const gh = vi.fn();
vi.mock('node:child_process', () => ({ execFileSync: (...args) => gh(...args) }));
vi.mock('node:fs', () => ({
  readFileSync: (path, encoding) => {
    if (path === 'package.json') return '{"version":"1.2.3"}';
    const bytes = files.get(path);
    if (!bytes) throw new Error('Missing ' + path);
    return encoding ? bytes.toString(encoding) : bytes;
  },
  writeFileSync: (path, data) => files.set(path, Buffer.from(data)),
}));

let draft;
const upload = vi.fn();
const publish = vi.fn();
const run = () => import('../publish-desktop.mjs');
const asset = path => ({
  name: path.split('/').pop(),
  state: 'uploaded',
  digest: 'sha256:' + createHash('sha256').update(files.get(path)).digest('hex'),
});

beforeEach(() => {
  vi.resetModules();
  vi.clearAllMocks();
  vi.stubEnv('GITHUB_REPOSITORY', 'test/repo');
  vi.stubEnv('GITHUB_SHA', 'commit');
  vi.stubGlobal('fetch', async () => new Response(files.get('dist-release/latest.json')));
  files.clear();
  for (const suffix of ['aarch64.dmg', 'aarch64.app.tar.gz', 'x64-setup.exe']) {
    const path = 'dist-release/local-schedule_1.2.3_' + suffix;
    files.set(path, Buffer.from(suffix));
    if (!suffix.endsWith('.dmg')) files.set(path + '.sig', Buffer.from('signature'));
  }
  draft = { id: 1, tag_name: 'v1.2.3', target_commitish: 'commit', draft: true, assets: [] };
  gh.mockImplementation((_, args) => {
    if (args.includes('--paginate')) return '1';
    if (args.includes('upload')) {
      const paths = args.slice(3, args.indexOf('--clobber'));
      draft.assets.push(...paths.map(asset));
      upload(paths);
    }
    if (args.includes('PATCH')) publish();
    return JSON.stringify(draft);
  });
});

afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

it('reuses uploaded bundles and signatures on retry', async () => {
  draft.assets = [...files.keys()].map(asset);
  await run();
  expect(upload).toHaveBeenCalledWith(['dist-release/latest.json']);
  expect(publish).toHaveBeenCalledOnce();
});

it.each([{ draft: false }, { target_commitish: 'another' }])('protects %j', async change => {
  Object.assign(draft, change);
  await expect(run()).rejects.toThrow();
  expect(upload).not.toHaveBeenCalled();
  expect(publish).not.toHaveBeenCalled();
});

it('stops before publishing if uploaded bytes differ', async () => {
  upload.mockImplementationOnce(() => { draft.assets[0].digest = 'corrupt'; });
  await expect(run()).rejects.toThrow('Digest mismatch');
  expect(publish).not.toHaveBeenCalled();
});
