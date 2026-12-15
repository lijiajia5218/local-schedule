export type SyncStateKind =
  | 'signed_out'
  | 'authenticating'
  | 'idle'
  | 'syncing'
  | 'synced'
  | 'offline'
  | 'auth_expired'
  | 'error';

export interface GoogleAccountProfile {
  sub: string;
  email: string;
  name: string;
  avatarUrl: string | null;
}

export interface SyncStatusSnapshot {
  supported: boolean;
  state: SyncStateKind;
  account: GoogleAccountProfile | null;
  deviceId: string;
  deviceName: string;
  autoSyncEnabled: boolean;
  syncIntervalSecs: number;
  lastSyncAt: string | null;
  pendingChanges: number;
  hasRemoteFile: boolean;
  lastError: string | null;
}

export interface SyncEntityCounts {
  weeklyFocus: number;
  dailyTask: number;
  dailyMemo: number;
  persistentGoal?: number;
}

export interface FirstSyncProbeResult {
  localCounts: SyncEntityCounts;
  remoteCounts: SyncEntityCounts | null;
  remoteModifiedAt: string | null;
  hasLocalData: boolean;
  hasRemoteData: boolean;
  switchedAccount: boolean;
  previousAccountSub: string | null;
  needsUserChoice: boolean;
}

export type FirstSyncStrategy = 'merge' | 'prefer_remote' | 'prefer_local';

export interface SyncResultSummary {
  status: string;
  appliedRemoteCount: number;
  pushedRemote: boolean;
  revision: number;
  syncedAt: string;
}

export interface SyncDataUpdatedPayload {
  appliedRemoteCount: number;
  syncedAt: string;
}
