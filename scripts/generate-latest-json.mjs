#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export function parseArgs(argv) {
  const args = {
    tag: '',
    releaseId: '',
    repo: process.env.GITHUB_REPOSITORY || 'lijiajia5218/local-schedule',
    out: 'latest.json',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    const next = argv[i + 1];
    if (key === '--tag' && next) {
      args.tag = next;
      i += 1;
    } else if (key === '--release-id' && next) {
      args.releaseId = next;
      i += 1;
    } else if (key === '--repo' && next) {
      args.repo = next;
      i += 1;
    } else if (key === '--out' && next) {
      args.out = next;
      i += 1;
    }
  }
  if (!args.tag) {
    throw new Error('Missing required --tag argument (e.g. --tag v0.6.4)');
  }
  return args;
}

function ghApiJson(endpoint) {
  const stdout = execFileSync('gh', ['api', endpoint], { encoding: 'utf8' });
  return JSON.parse(stdout);
}

function downloadAssetText(repo, assetId) {
  return execFileSync(
    'gh',
    ['api', '-H', 'Accept: application/octet-stream', `repos/${repo}/releases/assets/${assetId}`],
    { encoding: 'utf8' }
  ).trim();
}

export function findAsset(assets, suffix) {
  const match = assets.find((asset) => asset.name.endsWith(suffix));
  if (!match) {
    const available = assets.map((a) => a.name).join(', ');
    throw new Error(`Missing release asset ending with "${suffix}". Available: [${available}]`);
  }
  return match;
}

export function buildCanonicalAssetUrl(repo, tag, assetName) {
  return `https://github.com/${repo}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(assetName)}`;
}

export function buildUpdaterManifest({ repo, tag, release, macSig, winSig }) {
  const assets = Array.isArray(release.assets) ? release.assets : [];
  const macBundle = findAsset(assets, '_aarch64.app.tar.gz');
  const winBundle = findAsset(assets, '_x64-setup.exe');

  const trimmedMacSig = (macSig || '').trim();
  const trimmedWinSig = (winSig || '').trim();
  if (!trimmedMacSig || !trimmedWinSig) {
    throw new Error('Downloaded .sig file is empty');
  }

  const resolvedTag = release.tag_name || release.tagName || tag;
  const version = resolvedTag.replace(/^v/, '');
  const pubDate = release.published_at || release.publishedAt || new Date().toISOString();

  return {
    version,
    notes: release.body || '',
    pub_date: pubDate,
    platforms: {
      'darwin-aarch64': {
        signature: trimmedMacSig,
        url: buildCanonicalAssetUrl(repo, resolvedTag, macBundle.name),
      },
      'windows-x86_64': {
        signature: trimmedWinSig,
        url: buildCanonicalAssetUrl(repo, resolvedTag, winBundle.name),
      },
    },
  };
}

function fetchRelease(repo, tag, releaseId) {
  if (releaseId) {
    return ghApiJson(`repos/${repo}/releases/${releaseId}`);
  }
  const releases = ghApiJson(`repos/${repo}/releases?per_page=30`);
  const found = Array.isArray(releases) ? releases.find((r) => r.tag_name === tag) : null;
  if (!found) {
    throw new Error(`Release not found for tag "${tag}" in ${repo}`);
  }
  return found;
}

export function main() {
  const { tag, releaseId, repo, out } = parseArgs(process.argv.slice(2));
  const release = fetchRelease(repo, tag, releaseId);
  const assets = Array.isArray(release.assets) ? release.assets : [];

  const macSigAsset = findAsset(assets, '_aarch64.app.tar.gz.sig');
  const winSigAsset = findAsset(assets, '_x64-setup.exe.sig');

  const macSig = downloadAssetText(repo, macSigAsset.id);
  const winSig = downloadAssetText(repo, winSigAsset.id);

  const manifest = buildUpdaterManifest({
    repo,
    tag,
    release,
    macSig,
    winSig,
  });

  fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
  fs.writeFileSync(out, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');
  console.log(`Generated ${out} for ${tag} (${Object.keys(manifest.platforms).join(', ')})`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}
