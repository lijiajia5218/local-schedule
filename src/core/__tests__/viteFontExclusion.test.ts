import { describe, expect, it } from 'vitest';
import { shouldExcludeWindowsFonts } from '@/core/fontTarget';

describe('shouldExcludeWindowsFonts', () => {
  it('excludes fonts on macOS host by default', () => {
    expect(shouldExcludeWindowsFonts({}, 'darwin')).toBe(true);
  });

  it('bundles fonts on Windows and Linux hosts by default', () => {
    expect(shouldExcludeWindowsFonts({}, 'win32')).toBe(false);
    expect(shouldExcludeWindowsFonts({}, 'linux')).toBe(false);
  });

  it('respects Tauri target triple and platform env vars', () => {
    expect(
      shouldExcludeWindowsFonts({ TAURI_ENV_TARGET_TRIPLE: 'aarch64-apple-darwin' }, 'linux')
    ).toBe(true);
    expect(
      shouldExcludeWindowsFonts(
        { TAURI_ENV_TARGET_TRIPLE: 'x86_64-pc-windows-msvc' },
        'darwin'
      )
    ).toBe(false);
    expect(shouldExcludeWindowsFonts({ TAURI_ENV_PLATFORM: 'darwin' }, 'linux')).toBe(true);
    expect(shouldExcludeWindowsFonts({ TAURI_ENV_PLATFORM: 'windows' }, 'darwin')).toBe(false);
  });

  it('allows explicit VITE_BUNDLE_FONTS override', () => {
    expect(shouldExcludeWindowsFonts({ VITE_BUNDLE_FONTS: 'true' }, 'darwin')).toBe(false);
    expect(shouldExcludeWindowsFonts({ VITE_BUNDLE_FONTS: 'false' }, 'win32')).toBe(true);
  });
});
