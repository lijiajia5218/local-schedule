#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {
  buildUpdaterManifest,
  findAsset,
  parseArgs,
} from '../src/core/updaterManifest.js';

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

function main() {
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

main();
