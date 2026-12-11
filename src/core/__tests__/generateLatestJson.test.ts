import { describe, expect, it } from 'vitest';
import {
  buildCanonicalAssetUrl,
  buildUpdaterManifest,
  parseArgs,
} from '../../../scripts/generate-latest-json.mjs';

describe('generate-latest-json helpers', () => {
  it('parses --tag and optional --release-id arguments', () => {
    const parsed = parseArgs([
      '--tag',
      'v0.6.4',
      '--release-id',
      '123456',
      '--repo',
      'lijiajia5218/local-schedule',
      '--out',
      'dist/latest.json',
    ]);
    expect(parsed).toEqual({
      tag: 'v0.6.4',
      releaseId: '123456',
      repo: 'lijiajia5218/local-schedule',
      out: 'dist/latest.json',
    });
  });

  it('builds canonical tag download URLs even when draft assets have untagged URLs', () => {
    expect(
      buildCanonicalAssetUrl('lijiajia5218/local-schedule', 'v0.6.4', '_0.6.4_x64-setup.exe')
    ).toBe(
      'https://github.com/lijiajia5218/local-schedule/releases/download/v0.6.4/_0.6.4_x64-setup.exe'
    );

    const manifest = buildUpdaterManifest({
      repo: 'lijiajia5218/local-schedule',
      tag: 'v0.6.4',
      release: {
        tag_name: 'v0.6.4',
        body: 'release notes',
        published_at: null,
        assets: [
          {
            name: '_aarch64.app.tar.gz',
            url: 'https://github.com/lijiajia5218/local-schedule/releases/download/untagged-abc/_aarch64.app.tar.gz',
          },
          {
            name: '_0.6.4_x64-setup.exe',
            url: 'https://github.com/lijiajia5218/local-schedule/releases/download/untagged-abc/_0.6.4_x64-setup.exe',
          },
        ],
      },
      macSig: 'mac-sig-content\n',
      winSig: 'win-sig-content\n',
    });

    expect(manifest.version).toBe('0.6.4');
    expect(manifest.notes).toBe('release notes');
    expect(Number.isNaN(Date.parse(manifest.pub_date))).toBe(false);
    expect(manifest.platforms['darwin-aarch64']).toEqual({
      signature: 'mac-sig-content',
      url: 'https://github.com/lijiajia5218/local-schedule/releases/download/v0.6.4/_aarch64.app.tar.gz',
    });
    expect(manifest.platforms['windows-x86_64']).toEqual({
      signature: 'win-sig-content',
      url: 'https://github.com/lijiajia5218/local-schedule/releases/download/v0.6.4/_0.6.4_x64-setup.exe',
    });
  });

  it('throws when required platform bundle or signature is missing', () => {
    expect(() =>
      buildUpdaterManifest({
        repo: 'lijiajia5218/local-schedule',
        tag: 'v0.6.4',
        release: {
          tag_name: 'v0.6.4',
          assets: [{ name: '_0.6.4_x64-setup.exe' }],
        },
        macSig: 'mac-sig',
        winSig: 'win-sig',
      })
    ).toThrow(/Missing release asset ending with "_aarch64\.app\.tar\.gz"/);
  });
});
