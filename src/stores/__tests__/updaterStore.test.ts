import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';

const { mockCheck, mockGetVersion, mockIsTauri } = vi.hoisted(() => ({
  mockCheck: vi.fn(),
  mockGetVersion: vi.fn(),
  mockIsTauri: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-updater', () => ({
  check: mockCheck,
}));

vi.mock('@tauri-apps/api/app', () => ({
  getVersion: mockGetVersion,
}));

vi.mock('@tauri-apps/plugin-process', () => ({
  relaunch: vi.fn(),
}));

vi.mock('@/services/scheduleApi', () => ({
  isTauriRuntime: mockIsTauri,
}));

import { formatUpdaterError, useUpdaterStore } from '@/stores/updaterStore';

describe('formatUpdaterError', () => {
  it('surfaces Tauri string errors for missing release manifest instead of generic network failure', () => {
    const msg = formatUpdaterError(
      'Could not fetch a valid release JSON from the remote: HTTP status client error (404 Not Found)',
      'check'
    );
    expect(msg).toContain('远端更新清单暂不可用');
    expect(msg).toContain('404 Not Found');
  });

  it('surfaces signature verification failures accurately', () => {
    const msg = formatUpdaterError('minisign signature verification failed', 'download');
    expect(msg).toContain('签名校验失败');
    expect(msg).toContain('minisign signature verification failed');
  });

  it('surfaces timeout errors accurately', () => {
    const msg = formatUpdaterError(new Error('operation timed out after 15000ms'), 'check');
    expect(msg).toContain('检查更新超时');
  });

  it('falls back cleanly when error has no readable text', () => {
    expect(formatUpdaterError(null, 'check')).toBe('检查更新失败，请检查网络或稍后重试');
    expect(formatUpdaterError(undefined, 'download')).toBe('下载或安装更新失败，请稍后重试');
  });
});

describe('useUpdaterStore', () => {
  beforeEach(() => {
    setActivePinia(createPinia());
    mockCheck.mockReset();
    mockGetVersion.mockReset().mockResolvedValue('0.6.3');
    mockIsTauri.mockReset().mockReturnValue(true);
  });

  it('records diagnostic error message when Tauri updater rejects with a string', async () => {
    mockCheck.mockRejectedValueOnce(
      'Could not fetch a valid release JSON from the remote: 404 Not Found'
    );

    const store = useUpdaterStore();
    await store.checkForUpdates({ silent: false });

    expect(store.status).toBe('error');
    expect(store.errorMessage).toContain('远端更新清单暂不可用');
    expect(store.errorMessage).toContain('404 Not Found');
  });

  it('stays idle when silent check fails', async () => {
    mockCheck.mockRejectedValueOnce('network timeout');

    const store = useUpdaterStore();
    await store.checkForUpdates({ silent: true });

    expect(store.status).toBe('idle');
    expect(store.errorMessage).toBe('');
  });
});
