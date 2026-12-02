import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime } from '@/services/scheduleApi';
import type {
  FirstSyncProbeResult,
  FirstSyncStrategy,
  SyncResultSummary,
  SyncStatusSnapshot,
} from '@/types/sync';

const DESKTOP_ONLY_ERROR = 'Google 账号登录与云盘自动同步仅桌面客户端可用';

export function buildBrowserPreviewSyncStatus(): SyncStatusSnapshot {
  return {
    supported: false,
    state: 'signed_out',
    account: null,
    deviceId: 'browser-preview',
    deviceName: '浏览器预览',
    autoSyncEnabled: true,
    syncIntervalSecs: 300,
    lastSyncAt: null,
    pendingChanges: 0,
    hasRemoteFile: false,
    lastError: null,
  };
}

export const syncApi = {
  async getSyncStatus(): Promise<SyncStatusSnapshot> {
    if (!isTauriRuntime()) {
      return buildBrowserPreviewSyncStatus();
    }
    return invoke<SyncStatusSnapshot>('get_sync_status');
  },

  async startGoogleLogin(): Promise<SyncStatusSnapshot> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<SyncStatusSnapshot>('start_google_login');
  },

  async cancelGoogleLogin(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('cancel_google_login');
  },

  async logoutGoogle(): Promise<SyncStatusSnapshot> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<SyncStatusSnapshot>('logout_google');
  },

  async checkRemoteSyncProbe(): Promise<FirstSyncProbeResult> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<FirstSyncProbeResult>('check_remote_sync_probe');
  },

  async executeFirstSync(strategy: FirstSyncStrategy): Promise<SyncResultSummary> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<SyncResultSummary>('execute_first_sync', { strategy });
  },

  async triggerSyncNow(): Promise<SyncResultSummary> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<SyncResultSummary>('trigger_sync_now');
  },

  async updateSyncSettings(
    autoSyncEnabled: boolean,
    syncIntervalSecs: number
  ): Promise<SyncStatusSnapshot> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<SyncStatusSnapshot>('update_sync_settings', {
      autoSyncEnabled,
      syncIntervalSecs,
    });
  },

  async notifyWindowFocused(): Promise<void> {
    if (!isTauriRuntime()) return;
    return invoke<void>('notify_window_focused');
  },

  async openSyncBackupsDir(): Promise<void> {
    if (!isTauriRuntime()) {
      throw new Error(DESKTOP_ONLY_ERROR);
    }
    return invoke<void>('open_sync_backups_dir');
  },
};
