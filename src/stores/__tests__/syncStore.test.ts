import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import type { FirstSyncProbeResult, SyncResultSummary, SyncStatusSnapshot } from '@/types/sync';

const mockSyncApi = vi.hoisted(() => ({
  getSyncStatus: vi.fn(),
  startGoogleLogin: vi.fn(),
  cancelGoogleLogin: vi.fn(),
  logoutGoogle: vi.fn(),
  checkRemoteSyncProbe: vi.fn(),
  executeFirstSync: vi.fn(),
  triggerSyncNow: vi.fn(),
  updateSyncSettings: vi.fn(),
  notifyWindowFocused: vi.fn(),
  openSyncBackupsDir: vi.fn(),
}));

vi.mock('@/services/syncApi', () => ({
  buildBrowserPreviewSyncStatus: (): SyncStatusSnapshot => ({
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
  }),
  syncApi: mockSyncApi,
}));

import { scheduleApi } from '@/services/scheduleApi';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';

function makeSignedInStatus(overrides: Partial<SyncStatusSnapshot> = {}): SyncStatusSnapshot {
  return {
    supported: true,
    state: 'synced',
    account: {
      sub: 'sub-1',
      email: 'user@example.com',
      name: 'Test User',
      avatarUrl: null,
    },
    deviceId: 'dev-1',
    deviceName: 'MacBook Pro',
    autoSyncEnabled: true,
    syncIntervalSecs: 300,
    lastSyncAt: '2026-12-03T00:00:00Z',
    pendingChanges: 0,
    hasRemoteFile: true,
    lastError: null,
    ...overrides,
  };
}

describe('syncStore flows', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    setActivePinia(createPinia());
  });

  it('handles browser preview unsupported degradation cleanly', async () => {
    mockSyncApi.getSyncStatus.mockResolvedValue({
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
    });

    const syncStore = useSyncStore();
    const scheduleStore = useScheduleStore();
    await syncStore.init();

    expect(syncStore.isSupported).toBe(false);
    expect(syncStore.isSignedIn).toBe(false);

    await syncStore.startLogin();
    expect(mockSyncApi.startGoogleLogin).not.toHaveBeenCalled();
    expect(scheduleStore.toasts.some((t) => t.message.includes('仅桌面客户端可用'))).toBe(true);
  });

  it('maps status transitions and emits auth_expired toast once until recovered', async () => {
    mockSyncApi.getSyncStatus.mockResolvedValue(makeSignedInStatus({ state: 'idle' }));
    const syncStore = useSyncStore();
    const scheduleStore = useScheduleStore();
    await syncStore.init();

    expect(syncStore.isSignedIn).toBe(true);
    expect(syncStore.isAuthExpired).toBe(false);

    syncStore.applyStatusUpdate(makeSignedInStatus({ state: 'offline', pendingChanges: 2 }));
    expect(syncStore.isOffline).toBe(true);
    expect(syncStore.hasPendingChanges).toBe(true);

    // Consecutive auth_expired updates push toast only once
    syncStore.applyStatusUpdate(makeSignedInStatus({ state: 'auth_expired' }));
    syncStore.applyStatusUpdate(makeSignedInStatus({ state: 'auth_expired' }));
    expect(syncStore.isAuthExpired).toBe(true);
    expect(scheduleStore.toasts.filter((t) => t.message.includes('过期'))).toHaveLength(1);

    // Recovery resets once-guard
    syncStore.applyStatusUpdate(makeSignedInStatus({ state: 'synced' }));
    expect(syncStore.isAuthExpired).toBe(false);
  });

  it('flushes pending deletes before invoking triggerSyncNow', async () => {
    mockSyncApi.getSyncStatus.mockResolvedValue(makeSignedInStatus({ state: 'idle' }));
    const callOrder: string[] = [];
    const summary: SyncResultSummary = {
      status: 'synced',
      appliedRemoteCount: 0,
      pushedRemote: true,
      revision: 2,
      syncedAt: '2026-12-03T00:05:00Z',
    };

    const syncStore = useSyncStore();
    const scheduleStore = useScheduleStore();
    await syncStore.init();

    vi.spyOn(scheduleStore, 'flushPendingDeletes').mockImplementation(async () => {
      callOrder.push('flushPendingDeletes');
    });
    mockSyncApi.triggerSyncNow.mockImplementation(async () => {
      callOrder.push('triggerSyncNow');
      return summary;
    });

    await syncStore.triggerSyncNow();
    expect(callOrder).toEqual(['flushPendingDeletes', 'triggerSyncNow']);
  });

  it('refreshes view immediately when idle, and defers while inline editing is active', async () => {
    mockSyncApi.getSyncStatus.mockResolvedValue(makeSignedInStatus());
    const syncStore = useSyncStore();
    const scheduleStore = useScheduleStore();
    await syncStore.init();

    const getWeekSpy = vi.spyOn(scheduleApi, 'getWeek').mockImplementation(async (date) => ({
      weekStart: date,
      weekEnd: date,
      focuses: [],
      tasks: [],
      memos: [],
    }));
    const weekCount = scheduleStore.visibleWeekStarts.length;

    // 1. Not inline editing -> immediate refresh
    await syncStore.handleRemoteDataUpdated({
      appliedRemoteCount: 2,
      syncedAt: '2026-12-03T00:10:00Z',
    });
    expect(getWeekSpy).toHaveBeenCalledTimes(weekCount);

    // 2. Inline editing active -> deferred until endInlineEdit()
    scheduleStore.beginInlineEdit();
    await syncStore.handleRemoteDataUpdated({
      appliedRemoteCount: 1,
      syncedAt: '2026-12-03T00:11:00Z',
    });
    expect(getWeekSpy).toHaveBeenCalledTimes(weekCount);
    expect(scheduleStore.pendingRemoteRefresh).toBe(true);

    await scheduleStore.endInlineEdit();
    expect(getWeekSpy).toHaveBeenCalledTimes(weekCount * 2);
    expect(scheduleStore.pendingRemoteRefresh).toBe(false);
  });

  it('opens FirstSyncModal when both local and remote have data, and auto-executes otherwise', async () => {
    const syncStore = useSyncStore();
    const scheduleStore = useScheduleStore();
    vi.spyOn(scheduleStore, 'reloadVisibleData').mockResolvedValue();

    mockSyncApi.getSyncStatus.mockResolvedValue({
      supported: true,
      state: 'signed_out',
      account: null,
      deviceId: 'dev-1',
      deviceName: 'Mac',
      autoSyncEnabled: true,
      syncIntervalSecs: 300,
      lastSyncAt: null,
      pendingChanges: 0,
      hasRemoteFile: false,
      lastError: null,
    });
    await syncStore.init();

    // Branch 1: empty local + non-empty remote -> auto prefer_remote
    mockSyncApi.startGoogleLogin.mockResolvedValue(makeSignedInStatus({ state: 'idle' }));
    mockSyncApi.getSyncStatus.mockResolvedValue(makeSignedInStatus({ state: 'synced' }));
    mockSyncApi.checkRemoteSyncProbe.mockResolvedValue({
      localCounts: { weeklyFocus: 0, dailyTask: 0, dailyMemo: 0 },
      remoteCounts: { weeklyFocus: 1, dailyTask: 3, dailyMemo: 2 },
      remoteModifiedAt: '2026-12-02T10:00:00Z',
      hasLocalData: false,
      hasRemoteData: true,
      switchedAccount: false,
      previousAccountSub: null,
      needsUserChoice: false,
    } satisfies FirstSyncProbeResult);
    mockSyncApi.executeFirstSync.mockResolvedValue({
      status: 'synced',
      appliedRemoteCount: 6,
      pushedRemote: false,
      revision: 4,
      syncedAt: '2026-12-03T00:00:00Z',
    });

    await syncStore.startLogin();
    expect(mockSyncApi.executeFirstSync).toHaveBeenCalledWith('prefer_remote');
    expect(syncStore.showFirstSyncModal).toBe(false);

    // Branch 2: both non-empty -> opens FirstSyncModal
    mockSyncApi.executeFirstSync.mockClear();
    mockSyncApi.checkRemoteSyncProbe.mockResolvedValue({
      localCounts: { weeklyFocus: 2, dailyTask: 5, dailyMemo: 1 },
      remoteCounts: { weeklyFocus: 1, dailyTask: 3, dailyMemo: 2 },
      remoteModifiedAt: '2026-12-02T10:00:00Z',
      hasLocalData: true,
      hasRemoteData: true,
      switchedAccount: false,
      previousAccountSub: null,
      needsUserChoice: true,
    } satisfies FirstSyncProbeResult);

    await syncStore.startLogin();
    expect(mockSyncApi.executeFirstSync).not.toHaveBeenCalled();
    expect(syncStore.showFirstSyncModal).toBe(true);
    expect(syncStore.firstSyncProbe?.localCounts.dailyTask).toBe(5);
  });
});
