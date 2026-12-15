import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import { buildBrowserPreviewSyncStatus, syncApi } from '@/services/syncApi';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import type {
  FirstSyncProbeResult,
  FirstSyncStrategy,
  SyncDataUpdatedPayload,
  SyncResultSummary,
  SyncStatusSnapshot,
} from '@/types/sync';

type AutoToastMode = 'pulled' | 'uploaded' | 'connected' | 'manual';

export const useSyncStore = defineStore('sync', () => {
  const status = ref<SyncStatusSnapshot>(buildBrowserPreviewSyncStatus());
  const busy = ref(false);
  const firstSyncProbe = ref<FirstSyncProbeResult | null>(null);
  const showFirstSyncModal = ref(false);
  const firstSyncBusy = ref(false);

  let authExpiredNotified = false;
  let focusOutListenerAttached = false;

  const isSupported = computed(() => status.value.supported);
  const isSignedIn = computed(
    () => Boolean(status.value.account?.sub) && status.value.state !== 'signed_out'
  );
  const isAuthExpired = computed(() => status.value.state === 'auth_expired');
  const isOffline = computed(() => status.value.state === 'offline');
  const isSyncing = computed(() => status.value.state === 'syncing');
  const isAuthenticating = computed(() => status.value.state === 'authenticating');
  const hasPendingChanges = computed(() => status.value.pendingChanges > 0);

  async function init(): Promise<void> {
    try {
      const snap = await syncApi.getSyncStatus();
      applyStatusUpdate(snap);
    } catch {
      status.value = buildBrowserPreviewSyncStatus();
    }
  }

  function applyStatusUpdate(next: SyncStatusSnapshot): void {
    const scheduleStore = useScheduleStore();
    status.value = next;

    if (next.state === 'auth_expired') {
      if (!authExpiredNotified) {
        authExpiredNotified = true;
        scheduleStore.pushToast('Google 登录授权已过期，请重新登录以恢复云盘同步', 'error');
      }
    } else if (next.state === 'synced' || next.state === 'idle' || next.state === 'signed_out') {
      authExpiredNotified = false;
    }
  }

  async function handleRemoteDataUpdated(_payload?: SyncDataUpdatedPayload): Promise<void> {
    const scheduleStore = useScheduleStore();
    const goalStore = useGoalStore();
    if (scheduleStore.isEditingInline()) {
      scheduleStore.pendingRemoteRefresh = true;
      if (typeof window !== 'undefined' && !focusOutListenerAttached) {
        focusOutListenerAttached = true;
        const onFocusOut = () => {
          setTimeout(() => {
            if (!scheduleStore.isEditingInline()) {
              window.removeEventListener('focusout', onFocusOut);
              focusOutListenerAttached = false;
              if (scheduleStore.pendingRemoteRefresh) {
                scheduleStore.pendingRemoteRefresh = false;
                void Promise.all([scheduleStore.reloadVisibleData(), goalStore.loadGoals()]);
              }
            }
          }, 0);
        };
        window.addEventListener('focusout', onFocusOut);
      }
      return;
    }
    scheduleStore.pendingRemoteRefresh = false;
    await Promise.all([scheduleStore.reloadVisibleData(), goalStore.loadGoals()]);
  }

  async function confirmFirstSync(
    strategy: FirstSyncStrategy,
    toastMode: AutoToastMode = 'manual'
  ): Promise<SyncResultSummary | null> {
    const scheduleStore = useScheduleStore();
    firstSyncBusy.value = true;
    try {
      const res = await syncApi.executeFirstSync(strategy);
      showFirstSyncModal.value = false;
      firstSyncProbe.value = null;

      if (res.appliedRemoteCount > 0 || strategy === 'prefer_remote') {
        const goalStore = useGoalStore();
        await Promise.all([scheduleStore.reloadVisibleData(), goalStore.loadGoals()]);
      }
      applyStatusUpdate(await syncApi.getSyncStatus());

      if (toastMode === 'pulled') {
        scheduleStore.pushToast(`已从 Google 云盘同步 ${res.appliedRemoteCount} 条日程记录`, 'success');
      } else if (toastMode === 'uploaded') {
        scheduleStore.pushToast('已将本地日程备份至 Google 云盘', 'success');
      } else if (toastMode === 'connected') {
        scheduleStore.pushToast('已登录 Google 账号并开启自动同步', 'success');
      } else {
        scheduleStore.pushToast('首次云盘同步已完成', 'success');
      }
      return res;
    } catch (err) {
      scheduleStore.pushToast(err instanceof Error ? err.message : '首次同步失败', 'error');
      return null;
    } finally {
      firstSyncBusy.value = false;
    }
  }

  async function runPostLoginFirstSyncFlow(): Promise<void> {
    const probe = await syncApi.checkRemoteSyncProbe();
    if (probe.needsUserChoice) {
      firstSyncProbe.value = probe;
      showFirstSyncModal.value = true;
      return;
    }
    if (!probe.hasLocalData && probe.hasRemoteData) {
      await confirmFirstSync('prefer_remote', 'pulled');
    } else if (probe.hasLocalData && !probe.hasRemoteData) {
      await confirmFirstSync('prefer_local', 'uploaded');
    } else {
      await confirmFirstSync('merge', 'connected');
    }
  }

  async function startLogin(): Promise<void> {
    const scheduleStore = useScheduleStore();
    if (!status.value.supported) {
      scheduleStore.pushToast('Google 账号登录与云盘自动同步仅桌面客户端可用', 'info');
      return;
    }
    busy.value = true;
    status.value = { ...status.value, state: 'authenticating', lastError: null };
    try {
      const next = await syncApi.startGoogleLogin();
      applyStatusUpdate(next);
      await runPostLoginFirstSyncFlow();
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Google 登录失败';
      scheduleStore.pushToast(msg, msg.includes('取消') ? 'info' : 'error');
      try {
        applyStatusUpdate(await syncApi.getSyncStatus());
      } catch {
        // keep current status
      }
    } finally {
      busy.value = false;
    }
  }

  async function cancelLogin(): Promise<void> {
    await syncApi.cancelGoogleLogin();
    try {
      applyStatusUpdate(await syncApi.getSyncStatus());
    } catch {
      // ignore
    }
  }

  function dismissFirstSyncModal(): void {
    if (firstSyncBusy.value) return;
    showFirstSyncModal.value = false;
  }

  async function logout(): Promise<void> {
    const scheduleStore = useScheduleStore();
    busy.value = true;
    try {
      const next = await syncApi.logoutGoogle();
      showFirstSyncModal.value = false;
      firstSyncProbe.value = null;
      applyStatusUpdate(next);
      scheduleStore.pushToast('已退出 Google 账号，本地日程已完整保留', 'info');
    } catch (err) {
      scheduleStore.pushToast(err instanceof Error ? err.message : '退出登录失败', 'error');
    } finally {
      busy.value = false;
    }
  }

  async function triggerSyncNow(): Promise<SyncResultSummary | null> {
    const scheduleStore = useScheduleStore();
    if (!status.value.supported) {
      scheduleStore.pushToast('Google 云盘自动同步仅桌面客户端可用', 'info');
      return null;
    }
    if (!isSignedIn.value) {
      scheduleStore.pushToast('请先登录 Google 账号', 'info');
      return null;
    }
    busy.value = true;
    try {
      await scheduleStore.flushPendingDeletes();
      const summary = await syncApi.triggerSyncNow();
      applyStatusUpdate(await syncApi.getSyncStatus());
      if (summary.appliedRemoteCount > 0) {
        await handleRemoteDataUpdated({
          appliedRemoteCount: summary.appliedRemoteCount,
          syncedAt: summary.syncedAt,
        });
        scheduleStore.pushToast(`同步完成，已应用 ${summary.appliedRemoteCount} 条远端更新`, 'success');
      } else {
        scheduleStore.pushToast('同步完成，双端数据已一致', 'success');
      }
      return summary;
    } catch (err) {
      scheduleStore.pushToast(err instanceof Error ? err.message : '同步失败', 'error');
      try {
        applyStatusUpdate(await syncApi.getSyncStatus());
      } catch {
        // ignore
      }
      return null;
    } finally {
      busy.value = false;
    }
  }

  async function updateSyncSettings(
    autoSyncEnabled: boolean,
    syncIntervalSecs: number
  ): Promise<void> {
    const scheduleStore = useScheduleStore();
    try {
      const next = await syncApi.updateSyncSettings(autoSyncEnabled, syncIntervalSecs);
      applyStatusUpdate(next);
      scheduleStore.pushToast('已更新云盘同步设置', 'success');
    } catch (err) {
      scheduleStore.pushToast(err instanceof Error ? err.message : '保存同步设置失败', 'error');
    }
  }

  async function openBackupsDir(): Promise<void> {
    const scheduleStore = useScheduleStore();
    try {
      await syncApi.openSyncBackupsDir();
    } catch (err) {
      scheduleStore.pushToast(err instanceof Error ? err.message : '打开备份目录失败', 'error');
    }
  }

  async function notifyWindowFocused(): Promise<void> {
    if (!status.value.supported || !isSignedIn.value) return;
    await syncApi.notifyWindowFocused().catch(() => {});
  }

  return {
    status,
    busy,
    firstSyncProbe,
    showFirstSyncModal,
    firstSyncBusy,
    isSupported,
    isSignedIn,
    isAuthExpired,
    isOffline,
    isSyncing,
    isAuthenticating,
    hasPendingChanges,
    init,
    applyStatusUpdate,
    handleRemoteDataUpdated,
    startLogin,
    cancelLogin,
    confirmFirstSync,
    dismissFirstSyncModal,
    logout,
    triggerSyncNow,
    updateSyncSettings,
    openBackupsDir,
    notifyWindowFocused,
  };
});
