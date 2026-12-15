use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tauri::{AppHandle, Emitter};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{mpsc, Mutex as AsyncMutex};

use crate::core_schedule::{
    FirstSyncProbeResult, FirstSyncStrategy, GoogleAccountProfile, SyncDataUpdatedEvent,
    SyncEntityCounts, SyncResultSummary, SyncSnapshotV1, SyncStateRecord, SyncStatusSnapshot,
};
use crate::data_store::{ApplySyncedOutcome, DataStore};
use crate::export_service::write_pre_sync_backup;
use crate::google_auth::{AuthError, AuthManager};
use crate::google_drive::{DriveClient, DriveError, DriveFileMeta};
use crate::sync_merge::merge_snapshots;

const BACKOFF_SECS: [u64; 4] = [10, 30, 120, 300];
const FOCUS_SYNC_THROTTLE_SECS: u64 = 30;
const DEBOUNCE_SECS: u64 = 4;

fn local_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "LocalSchedule Desktop".to_string())
}

fn build_status_snapshot(state: &SyncStateRecord, live_state: Option<&str>) -> SyncStatusSnapshot {
    let account = match (&state.account_sub, &state.account_email, &state.account_name) {
        (Some(sub), Some(email), Some(name)) if !sub.trim().is_empty() => {
            Some(GoogleAccountProfile {
                sub: sub.clone(),
                email: email.clone(),
                name: name.clone(),
                avatar_url: state.account_avatar_url.clone(),
            })
        }
        _ => None,
    };
    let effective_state = live_state
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            if account.is_none() {
                "signed_out".to_string()
            } else {
                state.last_sync_status.clone()
            }
        });
    let pending_changes = (state.local_change_seq - state.last_synced_seq).max(0);
    SyncStatusSnapshot {
        supported: true,
        state: effective_state,
        account,
        device_id: state.device_id.clone(),
        device_name: local_device_name(),
        auto_sync_enabled: state.auto_sync_enabled,
        sync_interval_secs: state.sync_interval_secs,
        last_sync_at: state.last_sync_at.clone(),
        pending_changes,
        has_remote_file: state.remote_file_id.is_some(),
        last_error: state.last_sync_error.clone(),
    }
}

fn resolve_login_error_status(err: &AuthError, has_bound: bool, prev_status: &str) -> String {
    if !has_bound {
        return "signed_out".to_string();
    }
    match err {
        AuthError::InvalidGrant(_) => "auth_expired".to_string(),
        AuthError::Offline(_) => "offline".to_string(),
        AuthError::CancelledByUser(_) | AuthError::Timeout(_) => {
            if matches!(
                prev_status,
                "synced" | "idle" | "offline" | "error" | "auth_expired"
            ) {
                prev_status.to_string()
            } else {
                "idle".to_string()
            }
        }
        AuthError::MissingCredentials(_)
        | AuthError::KeyringError(_)
        | AuthError::ProtocolError(_) => {
            if prev_status == "auth_expired" {
                "auth_expired".to_string()
            } else {
                "error".to_string()
            }
        }
    }
}

fn empty_remote_snapshot(device_id: &str, device_name: &str) -> SyncSnapshotV1 {
    SyncSnapshotV1 {
        format_version: 1,
        schema_version: 5,
        revision: 0,
        exported_at: Utc::now().to_rfc3339(),
        device_id: device_id.to_string(),
        device_name: device_name.to_string(),
        weekly_focus: vec![],
        daily_task: vec![],
        daily_memo: vec![],
        persistent_goals: vec![],
        tombstones: vec![],
        synced_settings: None,
    }
}

pub struct SyncEngine {
    store: Arc<Mutex<DataStore>>,
    auth: Arc<AuthManager>,
    drive: Arc<DriveClient>,
    sync_lock: AsyncMutex<()>,
    is_syncing: AtomicBool,
    is_authenticating: AtomicBool,
    pending_resync: AtomicBool,
    shutdown: Arc<AtomicBool>,
    debounce_tx: mpsc::UnboundedSender<()>,
    debounce_rx: Mutex<Option<mpsc::UnboundedReceiver<()>>>,
    last_sync_attempt: Mutex<Option<Instant>>,
    failure_streak: AtomicU32,
}

impl SyncEngine {
    pub fn new(
        store: Arc<Mutex<DataStore>>,
        shutdown: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let auth = Arc::new(AuthManager::new_default()?);
        let drive = Arc::new(DriveClient::new_default()?);
        let (debounce_tx, debounce_rx) = mpsc::unbounded_channel();
        Ok(Self {
            store,
            auth,
            drive,
            sync_lock: AsyncMutex::new(()),
            is_syncing: AtomicBool::new(false),
            is_authenticating: AtomicBool::new(false),
            pending_resync: AtomicBool::new(false),
            shutdown,
            debounce_tx,
            debounce_rx: Mutex::new(Some(debounce_rx)),
            last_sync_attempt: Mutex::new(None),
            failure_streak: AtomicU32::new(0),
        })
    }

    pub fn sync_lock(&self) -> &AsyncMutex<()> {
        &self.sync_lock
    }

    pub fn notify_local_change(&self) {
        let _ = self.debounce_tx.send(());
    }

    pub fn get_status_snapshot(&self) -> Result<SyncStatusSnapshot, String> {
        let state = {
            let store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            store.get_sync_state()?
        };
        let live = if self.is_authenticating.load(Ordering::SeqCst) {
            Some("authenticating")
        } else if self.is_syncing.load(Ordering::SeqCst) {
            Some("syncing")
        } else {
            None
        };
        Ok(build_status_snapshot(&state, live))
    }

    fn emit_status(&self, app: &AppHandle, live_state: Option<&str>) {
        if let Ok(state) = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            store.get_sync_state()
        } {
            let snap = build_status_snapshot(&state, live_state);
            let _ = app.emit("sync-status-changed", &snap);
        }
    }

    pub async fn start_google_login(&self, app: &AppHandle) -> Result<SyncStatusSnapshot, String> {
        self.is_authenticating.store(true, Ordering::SeqCst);
        self.emit_status(app, Some("authenticating"));

        let app_for_open = app.clone();
        let login_res = self
            .auth
            .start_login(move |url| {
                app_for_open
                    .opener()
                    .open_url(url, None::<&str>)
                    .map_err(|e| format!("{}", e))
            })
            .await;

        self.is_authenticating.store(false, Ordering::SeqCst);

        let profile = match login_res {
            Ok(p) => p,
            Err(err) => {
                let msg = err.to_string();
                {
                    if let Ok(store) = self.store.lock() {
                        let (has_bound, prev_status, prev_error) = store
                            .get_sync_state()
                            .map(|s| {
                                let bound = s
                                    .account_sub
                                    .as_deref()
                                    .map(|sub| !sub.trim().is_empty())
                                    .unwrap_or(false);
                                (bound, s.last_sync_status, s.last_sync_error)
                            })
                            .unwrap_or((false, "signed_out".to_string(), None));
                        let fallback_status =
                            resolve_login_error_status(&err, has_bound, &prev_status);
                        let next_error = if matches!(err, AuthError::CancelledByUser(_))
                            && prev_status == "auth_expired"
                        {
                            prev_error
                                .as_deref()
                                .or(Some(msg.as_str()))
                                .map(str::to_string)
                        } else {
                            Some(msg.clone())
                        };
                        let _ = store.set_sync_status(&fallback_status, next_error.as_deref());
                    }
                }
                self.emit_status(app, None);
                return Err(msg);
            }
        };

        let snap = {
            let mut store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            let state = store.set_account_bound(&profile)?;
            build_status_snapshot(&state, None)
        };

        crate::show_main_window(app);
        let _ = app.emit("auth-state-changed", &snap);
        let _ = app.emit("sync-status-changed", &snap);
        Ok(snap)
    }

    pub fn cancel_google_login(&self, app: &AppHandle) {
        self.auth.cancel_login();
        self.is_authenticating.store(false, Ordering::SeqCst);
        self.emit_status(app, None);
    }

    pub async fn logout_google(&self, app: &AppHandle) -> Result<SyncStatusSnapshot, String> {
        let _guard = self.sync_lock.lock().await;
        let _ = self.auth.logout().await;
        self.failure_streak.store(0, Ordering::SeqCst);

        let snap = {
            let mut store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            let state = store.clear_account_on_logout()?;
            build_status_snapshot(&state, None)
        };
        let _ = app.emit("auth-state-changed", &snap);
        let _ = app.emit("sync-status-changed", &snap);
        Ok(snap)
    }

    pub fn update_sync_settings(
        &self,
        app: &AppHandle,
        auto_sync_enabled: bool,
        sync_interval_secs: i64,
    ) -> Result<SyncStatusSnapshot, String> {
        let snap = {
            let mut store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            let state = store.update_sync_settings(auto_sync_enabled, sync_interval_secs)?;
            build_status_snapshot(&state, None)
        };
        let _ = app.emit("sync-status-changed", &snap);
        Ok(snap)
    }

    async fn get_token_for_state(
        &self,
        app: &AppHandle,
        account_sub: Option<&str>,
        force_refresh: bool,
    ) -> Result<String, String> {
        match self
            .auth
            .get_valid_access_token(account_sub, force_refresh)
            .await
        {
            Ok(tok) => Ok(tok),
            Err(AuthError::InvalidGrant(msg)) => {
                self.auth.clear_credentials_on_invalid_grant().await;
                if let Ok(store) = self.store.lock() {
                    let _ = store.set_sync_status("auth_expired", Some(&msg));
                    if let Ok(st) = store.get_sync_state() {
                        let snap = build_status_snapshot(&st, Some("auth_expired"));
                        let _ = app.emit("auth-state-changed", &snap);
                        let _ = app.emit("sync-status-changed", &snap);
                    }
                }
                Err(msg)
            }
            Err(AuthError::Offline(msg)) => {
                if let Ok(store) = self.store.lock() {
                    let _ = store.set_sync_status("offline", Some(&msg));
                }
                self.emit_status(app, Some("offline"));
                Err(msg)
            }
            Err(err) => {
                let msg = err.to_string();
                if let Ok(store) = self.store.lock() {
                    let _ = store.set_sync_status("error", Some(&msg));
                }
                self.emit_status(app, Some("error"));
                Err(msg)
            }
        }
    }

    async fn with_drive_auth<T, F, Fut>(
        &self,
        app: &AppHandle,
        account_sub: Option<&str>,
        op: F,
    ) -> Result<T, DriveError>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T, DriveError>>,
    {
        let token = self
            .get_token_for_state(app, account_sub, false)
            .await
            .map_err(DriveError::AuthHandled)?;
        match op(token).await {
            Err(DriveError::Unauthorized) => {
                let fresh = self
                    .get_token_for_state(app, account_sub, true)
                    .await
                    .map_err(DriveError::AuthHandled)?;
                op(fresh).await
            }
            other => other,
        }
    }

    fn handle_drive_error(&self, app: &AppHandle, err: &DriveError) -> String {
        if let DriveError::AuthHandled(msg) = err {
            return msg.clone();
        }
        let msg = err.to_string();
        let next_status = match err {
            DriveError::Offline(_) => "offline",
            DriveError::Unauthorized => "auth_expired",
            DriveError::AuthHandled(_) => unreachable!(),
            _ => "error",
        };
        if let Ok(store) = self.store.lock() {
            let _ = store.set_sync_status(next_status, Some(&msg));
        }
        self.emit_status(app, Some(next_status));
        msg
    }

    async fn resolve_primary_remote_file(
        &self,
        app: &AppHandle,
        account_sub: Option<&str>,
    ) -> Result<Option<(DriveFileMeta, SyncSnapshotV1)>, String> {
        let files = self
            .with_drive_auth(app, account_sub, |tok| {
                let drive = self.drive.clone();
                async move { drive.find_snapshot_files(&tok).await }
            })
            .await
            .map_err(|e| self.handle_drive_error(app, &e))?;

        if files.is_empty() {
            return Ok(None);
        }

        if files.len() == 1 {
            let meta = files[0].clone();
            let fid = meta.id.clone();
            let snap = self
                .with_drive_auth(app, account_sub, |tok| {
                    let drive = self.drive.clone();
                    let fid = fid.clone();
                    async move { drive.download_snapshot(&tok, &fid).await }
                })
                .await
                .map_err(|e| self.handle_drive_error(app, &e))?;
            return Ok(Some((meta, snap)));
        }

        // Duplicate snapshot self-healing: pick highest revision (or newest modifiedTime), merge all, delete duplicates
        let mut best_idx = 0usize;
        let mut best_rev = i64::MIN;
        for (idx, meta) in files.iter().enumerate() {
            let rev = meta
                .app_properties
                .as_ref()
                .and_then(|p| p.get("revision"))
                .and_then(|r| r.parse::<i64>().ok())
                .unwrap_or(0);
            if rev > best_rev {
                best_rev = rev;
                best_idx = idx;
            }
        }

        let primary_meta = files[best_idx].clone();
        let primary_id = primary_meta.id.clone();
        let mut combined = self
            .with_drive_auth(app, account_sub, |tok| {
                let drive = self.drive.clone();
                let pid = primary_id.clone();
                async move { drive.download_snapshot(&tok, &pid).await }
            })
            .await
            .map_err(|e| self.handle_drive_error(app, &e))?;

        let mut dup_ids = Vec::new();
        for (idx, meta) in files.iter().enumerate() {
            if idx == best_idx {
                continue;
            }
            let fid = meta.id.clone();
            if let Ok(other_snap) = self
                .with_drive_auth(app, account_sub, |tok| {
                    let drive = self.drive.clone();
                    let fid = fid.clone();
                    async move { drive.download_snapshot(&tok, &fid).await }
                })
                .await
            {
                combined = merge_snapshots(&combined, &other_snap, Utc::now()).snapshot;
            }
            dup_ids.push(meta.id.clone());
        }

        let updated_meta = self
            .with_drive_auth(app, account_sub, |tok| {
                let drive = self.drive.clone();
                let pid = primary_id.clone();
                let snap = combined.clone();
                async move { drive.update_snapshot(&tok, &pid, &snap).await }
            })
            .await
            .map_err(|e| self.handle_drive_error(app, &e))?;

        for dup_id in dup_ids {
            let _ = self
                .with_drive_auth(app, account_sub, |tok| {
                    let drive = self.drive.clone();
                    let dup_id = dup_id.clone();
                    async move { drive.delete_file(&tok, &dup_id).await }
                })
                .await;
        }

        Ok(Some((updated_meta, combined)))
    }

    pub async fn check_remote_sync_probe(
        &self,
        app: &AppHandle,
    ) -> Result<FirstSyncProbeResult, String> {
        let _guard = self.sync_lock.lock().await;
        let (local_counts, state) = {
            let store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            (store.count_business_records()?, store.get_sync_state()?)
        };
        let account_sub = state
            .account_sub
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "尚未登录 Google 账号".to_string())?;

        let switched_account = state
            .last_synced_account_sub
            .as_deref()
            .map(|prev| !prev.trim().is_empty() && prev != account_sub)
            .unwrap_or(false);

        let remote = self
            .resolve_primary_remote_file(app, Some(account_sub))
            .await?;

        let (remote_counts, remote_modified_at, has_remote_data) = match remote {
            Some((meta, snap)) => {
                let counts = SyncEntityCounts {
                    weekly_focus: snap.weekly_focus.len(),
                    daily_task: snap.daily_task.len(),
                    daily_memo: snap.daily_memo.len(),
                    persistent_goal: snap.persistent_goals.len(),
                };
                let has_data = counts.total() > 0 || !snap.tombstones.is_empty();
                (Some(counts), meta.modified_time, has_data)
            }
            None => (None, None, false),
        };

        let has_local_data = local_counts.total() > 0;
        let needs_user_choice =
            (has_local_data && has_remote_data) || (has_local_data && switched_account);

        Ok(FirstSyncProbeResult {
            local_counts,
            remote_counts,
            remote_modified_at,
            has_local_data,
            has_remote_data,
            switched_account,
            previous_account_sub: state.last_synced_account_sub,
            needs_user_choice,
        })
    }

    fn create_pre_sync_backup(&self) -> Result<(), String> {
        let (backups_dir, payload) = {
            let store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            (store.backups_dir(), store.export_all()?)
        };
        write_pre_sync_backup(&backups_dir, &payload)?;
        Ok(())
    }

    pub async fn execute_first_sync(
        &self,
        app: &AppHandle,
        strategy: FirstSyncStrategy,
    ) -> Result<SyncResultSummary, String> {
        let _guard = self.sync_lock.lock().await;
        self.is_syncing.store(true, Ordering::SeqCst);
        self.emit_status(app, Some("syncing"));

        let res = self.execute_first_sync_inner(app, strategy).await;

        self.is_syncing.store(false, Ordering::SeqCst);
        self.emit_status(app, None);
        res
    }

    async fn execute_first_sync_inner(
        &self,
        app: &AppHandle,
        strategy: FirstSyncStrategy,
    ) -> Result<SyncResultSummary, String> {
        let dev_name = local_device_name();

        // Always create a safety backup before modifying local state on first sync
        self.create_pre_sync_backup()?;

        for attempt in 0..3 {
            let (state, local_snap, local_seq) = {
                let store = self
                    .store
                    .lock()
                    .map_err(|_| "获取数据库锁失败".to_string())?;
                let st = store.get_sync_state()?;
                let (snap, seq) = store.export_sync_snapshot(&dev_name)?;
                (st, snap, seq)
            };
            let account_sub = state
                .account_sub
                .clone()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "尚未登录 Google 账号".to_string())?;

            let remote_opt = self
                .resolve_primary_remote_file(app, Some(&account_sub))
                .await?;
            let now_str = Utc::now().to_rfc3339();

            let (final_snap, applied_remote_count, changed_memos, pushed_remote, final_meta, replace_local) =
                match strategy {
                    FirstSyncStrategy::PreferRemote => match remote_opt {
                        Some((meta, remote_snap)) => {
                            let applied = remote_snap.weekly_focus.len()
                                + remote_snap.daily_task.len()
                                + remote_snap.daily_memo.len()
                                + remote_snap.persistent_goals.len();
                            let memo_ids: Vec<String> = remote_snap
                                .daily_memo
                                .iter()
                                .map(|m| m.id.clone())
                                .collect();
                            (remote_snap, applied, memo_ids, false, meta, true)
                        }
                        None => {
                            let empty = empty_remote_snapshot(&state.device_id, &dev_name);
                            let created = self
                                .with_drive_auth(app, Some(&account_sub), |tok| {
                                    let drive = self.drive.clone();
                                    let snap = empty.clone();
                                    async move { drive.create_snapshot(&tok, &snap).await }
                                })
                                .await
                                .map_err(|e| self.handle_drive_error(app, &e))?;
                            (empty, 0, vec![], true, created, true)
                        }
                    },
                    FirstSyncStrategy::PreferLocal => {
                        let mut upload_snap = local_snap.clone();
                        let base_rev = remote_opt.as_ref().map(|(_, s)| s.revision).unwrap_or(0);
                        upload_snap.revision = base_rev.max(upload_snap.revision) + 1;
                        upload_snap.exported_at = now_str.clone();
                        let meta = match remote_opt {
                            Some((existing_meta, _)) => {
                                let fid = existing_meta.id;
                                self.with_drive_auth(app, Some(&account_sub), |tok| {
                                    let drive = self.drive.clone();
                                    let fid = fid.clone();
                                    let snap = upload_snap.clone();
                                    async move { drive.update_snapshot(&tok, &fid, &snap).await }
                                })
                                .await
                                .map_err(|e| self.handle_drive_error(app, &e))?
                            }
                            None => {
                                self.with_drive_auth(app, Some(&account_sub), |tok| {
                                    let drive = self.drive.clone();
                                    let snap = upload_snap.clone();
                                    async move { drive.create_snapshot(&tok, &snap).await }
                                })
                                .await
                                .map_err(|e| self.handle_drive_error(app, &e))?
                            }
                        };
                        (upload_snap, 0, vec![], true, meta, false)
                    }
                    FirstSyncStrategy::Merge => match remote_opt {
                        None => {
                            let mut upload_snap = local_snap.clone();
                            upload_snap.revision = upload_snap.revision.max(0) + 1;
                            upload_snap.exported_at = now_str.clone();
                            let created = self
                                .with_drive_auth(app, Some(&account_sub), |tok| {
                                    let drive = self.drive.clone();
                                    let snap = upload_snap.clone();
                                    async move { drive.create_snapshot(&tok, &snap).await }
                                })
                                .await
                                .map_err(|e| self.handle_drive_error(app, &e))?;
                            (upload_snap, 0, vec![], true, created, false)
                        }
                        Some((meta, remote_snap)) => {
                            let merged = merge_snapshots(&local_snap, &remote_snap, Utc::now());
                            let (uploaded_meta, pushed) = if merged.need_push {
                                let fid = meta.id.clone();
                                let up = self
                                    .with_drive_auth(app, Some(&account_sub), |tok| {
                                        let drive = self.drive.clone();
                                        let fid = fid.clone();
                                        let snap = merged.snapshot.clone();
                                        async move { drive.update_snapshot(&tok, &fid, &snap).await }
                                    })
                                    .await
                                    .map_err(|e| self.handle_drive_error(app, &e))?;
                                (up, true)
                            } else {
                                (meta, false)
                            };
                            (
                                merged.snapshot,
                                merged.applied_remote_count,
                                merged.changed_memo_ids,
                                pushed,
                                uploaded_meta,
                                merged.applied_remote_count > 0,
                            )
                        }
                    },
                };

            let outcome = {
                let mut store = self
                    .store
                    .lock()
                    .map_err(|_| "获取数据库锁失败".to_string())?;
                store.apply_synced_snapshot(
                    &final_snap,
                    &changed_memos,
                    replace_local,
                    Some(&final_meta.id),
                    final_meta.md5_checksum.as_deref(),
                    final_meta.modified_time.as_deref(),
                    final_meta.version.as_deref(),
                    final_snap.revision,
                    local_seq,
                    &now_str,
                    Some(&account_sub),
                )?
            };

            if outcome == ApplySyncedOutcome::StaleLocalSeq {
                if matches!(strategy, FirstSyncStrategy::Merge) && attempt < 2 {
                    continue;
                }
                if let Ok(store) = self.store.lock() {
                    let _ = store.set_sync_status("idle", None);
                }
                let msg = match strategy {
                    FirstSyncStrategy::PreferRemote => {
                        "首次同步期间检测到新的本地修改，已保留本地数据，请重新确认同步策略"
                    }
                    _ => "本地数据在首次同步期间持续变更，已保留最新本地修改，请重试",
                };
                return Err(msg.to_string());
            }

            if replace_local {
                let _ = app.emit(
                    "sync-data-updated",
                    &SyncDataUpdatedEvent {
                        applied_remote_count,
                        synced_at: now_str.clone(),
                    },
                );
            }

            self.failure_streak.store(0, Ordering::SeqCst);
            return Ok(SyncResultSummary {
                status: "synced".to_string(),
                applied_remote_count,
                pushed_remote,
                revision: final_snap.revision,
                synced_at: now_str,
            });
        }

        Err("首次同步重试次数耗尽".to_string())
    }

    pub async fn sync_now(
        &self,
        app: &AppHandle,
        manual: bool,
    ) -> Result<SyncResultSummary, String> {
        if manual {
            self.failure_streak.store(0, Ordering::SeqCst);
        } else if self.is_syncing.load(Ordering::SeqCst) {
            self.pending_resync.store(true, Ordering::SeqCst);
            let st = {
                let store = self
                    .store
                    .lock()
                    .map_err(|_| "获取数据库锁失败".to_string())?;
                store.get_sync_state()?
            };
            return Ok(SyncResultSummary {
                status: st.last_sync_status,
                applied_remote_count: 0,
                pushed_remote: false,
                revision: st.remote_revision,
                synced_at: st.last_sync_at.unwrap_or_default(),
            });
        }

        let _guard = self.sync_lock.lock().await;
        if let Ok(mut last) = self.last_sync_attempt.lock() {
            *last = Some(Instant::now());
        }

        let mut final_summary: Option<SyncResultSummary>;
        loop {
            self.pending_resync.store(false, Ordering::SeqCst);
            self.is_syncing.store(true, Ordering::SeqCst);
            self.emit_status(app, Some("syncing"));

            let run_res = self.run_single_sync_pass(app).await;

            self.is_syncing.store(false, Ordering::SeqCst);
            self.emit_status(app, None);

            match run_res {
                Ok(summary) => {
                    self.failure_streak.store(0, Ordering::SeqCst);
                    final_summary = Some(summary);
                    if !self.pending_resync.load(Ordering::SeqCst) {
                        break;
                    }
                }
                Err(err) => {
                    self.failure_streak.fetch_add(1, Ordering::SeqCst);
                    return Err(err);
                }
            }
        }

        Ok(final_summary.unwrap_or_else(|| SyncResultSummary {
            status: "synced".to_string(),
            applied_remote_count: 0,
            pushed_remote: false,
            revision: 0,
            synced_at: Utc::now().to_rfc3339(),
        }))
    }

    async fn run_single_sync_pass(&self, app: &AppHandle) -> Result<SyncResultSummary, String> {
        let state = {
            let store = self
                .store
                .lock()
                .map_err(|_| "获取数据库锁失败".to_string())?;
            store.get_sync_state()?
        };
        let account_sub = state
            .account_sub
            .clone()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "尚未登录 Google 账号".to_string())?;

        // Fast-path: if we already track remote_file_id and local has no pending changes, check metadata only
        if let Some(ref fid) = state.remote_file_id {
            if state.local_change_seq == state.last_synced_seq {
                let fid_c = fid.clone();
                match self
                    .with_drive_auth(app, Some(&account_sub), |tok| {
                        let drive = self.drive.clone();
                        let fid_c = fid_c.clone();
                        async move { drive.get_file_metadata(&tok, &fid_c).await }
                    })
                    .await
                {
                    Ok(meta) => {
                        if meta.md5_checksum.is_some() && meta.md5_checksum == state.remote_md5 {
                            let now_str = Utc::now().to_rfc3339();
                            let dev_name = local_device_name();
                            let (dummy_snap, seq) = {
                                let store = self
                                    .store
                                    .lock()
                                    .map_err(|_| "获取数据库锁失败".to_string())?;
                                store.export_sync_snapshot(&dev_name)?
                            };
                            if seq == state.last_synced_seq {
                                let mut store = self
                                    .store
                                    .lock()
                                    .map_err(|_| "获取数据库锁失败".to_string())?;
                                store.apply_synced_snapshot(
                                    &dummy_snap,
                                    &[],
                                    false,
                                    Some(&meta.id),
                                    meta.md5_checksum.as_deref(),
                                    meta.modified_time.as_deref(),
                                    meta.version.as_deref(),
                                    state.remote_revision,
                                    seq,
                                    &now_str,
                                    None,
                                )?;
                                return Ok(SyncResultSummary {
                                    status: "synced".to_string(),
                                    applied_remote_count: 0,
                                    pushed_remote: false,
                                    revision: state.remote_revision,
                                    synced_at: now_str,
                                });
                            }
                        }
                    }
                    Err(DriveError::ApiError(_)) => {
                        // File might have been deleted or missing; fall through to full discovery
                    }
                    Err(err) => {
                        return Err(self.handle_drive_error(app, &err));
                    }
                }
            }
        }

        // Full sync with optimistic pre-upload metadata recheck loop (up to 3 attempts)
        let dev_name = local_device_name();
        let retry_delays = [1u64, 2, 4];
        let mut pre_sync_backed_up = false;

        for attempt in 0..3 {
            let remote_opt = self
                .resolve_primary_remote_file(app, Some(&account_sub))
                .await?;
            let (local_snap, local_seq) = {
                let store = self
                    .store
                    .lock()
                    .map_err(|_| "获取数据库锁失败".to_string())?;
                store.export_sync_snapshot(&dev_name)?
            };
            let now_str = Utc::now().to_rfc3339();

            match remote_opt {
                None => {
                    let mut upload_snap = local_snap;
                    upload_snap.revision = upload_snap.revision.max(0) + 1;
                    upload_snap.exported_at = now_str.clone();
                    let created_meta = self
                        .with_drive_auth(app, Some(&account_sub), |tok| {
                            let drive = self.drive.clone();
                            let snap = upload_snap.clone();
                            async move { drive.create_snapshot(&tok, &snap).await }
                        })
                        .await
                        .map_err(|e| self.handle_drive_error(app, &e))?;

                    {
                        let mut store = self
                            .store
                            .lock()
                            .map_err(|_| "获取数据库锁失败".to_string())?;
                        store.apply_synced_snapshot(
                            &upload_snap,
                            &[],
                            false,
                            Some(&created_meta.id),
                            created_meta.md5_checksum.as_deref(),
                            created_meta.modified_time.as_deref(),
                            created_meta.version.as_deref(),
                            upload_snap.revision,
                            local_seq,
                            &now_str,
                            Some(&account_sub),
                        )?;
                    }
                    return Ok(SyncResultSummary {
                        status: "synced".to_string(),
                        applied_remote_count: 0,
                        pushed_remote: true,
                        revision: upload_snap.revision,
                        synced_at: now_str,
                    });
                }
                Some((baseline_meta, remote_snap)) => {
                    let merge_out = merge_snapshots(&local_snap, &remote_snap, Utc::now());

                    let (final_meta, pushed) = if merge_out.need_push {
                        let fid = baseline_meta.id.clone();
                        let latest_meta = self
                            .with_drive_auth(app, Some(&account_sub), |tok| {
                                let drive = self.drive.clone();
                                let fid = fid.clone();
                                async move { drive.get_file_metadata(&tok, &fid).await }
                            })
                            .await
                            .map_err(|e| self.handle_drive_error(app, &e))?;

                        let changed_before_upload = latest_meta.version != baseline_meta.version
                            || latest_meta.md5_checksum != baseline_meta.md5_checksum;
                        if changed_before_upload {
                            if attempt < 2 {
                                tokio::time::sleep(Duration::from_secs(retry_delays[attempt])).await;
                                continue;
                            }
                            let msg = "云端同步存在连续并发冲突，已重试 3 次，请稍后重试".to_string();
                            if let Ok(store) = self.store.lock() {
                                let _ = store.set_sync_status("error", Some(&msg));
                            }
                            return Err(msg);
                        }

                        match self
                            .with_drive_auth(app, Some(&account_sub), |tok| {
                                let drive = self.drive.clone();
                                let fid = fid.clone();
                                let snap = merge_out.snapshot.clone();
                                async move { drive.update_snapshot(&tok, &fid, &snap).await }
                            })
                            .await
                        {
                            Ok(meta) => (meta, true),
                            Err(DriveError::PreconditionFailed(_)) if attempt < 2 => {
                                tokio::time::sleep(Duration::from_secs(retry_delays[attempt])).await;
                                continue;
                            }
                            Err(err) => {
                                return Err(self.handle_drive_error(app, &err));
                            }
                        }
                    } else {
                        (baseline_meta, false)
                    };

                    if merge_out.applied_remote_count > 0 && !pre_sync_backed_up {
                        self.create_pre_sync_backup()?;
                        pre_sync_backed_up = true;
                    }

                    let outcome = {
                        let mut store = self
                            .store
                            .lock()
                            .map_err(|_| "获取数据库锁失败".to_string())?;
                        store.apply_synced_snapshot(
                            &merge_out.snapshot,
                            &merge_out.changed_memo_ids,
                            merge_out.applied_remote_count > 0,
                            Some(&final_meta.id),
                            final_meta.md5_checksum.as_deref(),
                            final_meta.modified_time.as_deref(),
                            final_meta.version.as_deref(),
                            merge_out.snapshot.revision,
                            local_seq,
                            &now_str,
                            Some(&account_sub),
                        )?
                    };

                    if outcome == ApplySyncedOutcome::StaleLocalSeq {
                        if attempt < 2 {
                            continue;
                        }
                        if let Ok(store) = self.store.lock() {
                            let _ = store.set_sync_status("idle", None);
                        }
                        return Err(
                            "本地数据在同步期间持续变更，已保留最新本地修改，稍后将自动继续同步"
                                .to_string(),
                        );
                    }

                    if merge_out.applied_remote_count > 0 {
                        let _ = app.emit(
                            "sync-data-updated",
                            &SyncDataUpdatedEvent {
                                applied_remote_count: merge_out.applied_remote_count,
                                synced_at: now_str.clone(),
                            },
                        );
                    }

                    return Ok(SyncResultSummary {
                        status: "synced".to_string(),
                        applied_remote_count: merge_out.applied_remote_count,
                        pushed_remote: pushed,
                        revision: merge_out.snapshot.revision,
                        synced_at: now_str,
                    });
                }
            }
        }

        Err("同步重试次数耗尽".to_string())
    }

    pub async fn notify_window_focused(&self, app: &AppHandle) {
        let should_sync = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Ok(st) = store.get_sync_state() else {
                return;
            };
            st.account_sub.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
                && st.auto_sync_enabled
                && st.last_sync_status != "auth_expired"
        };
        if !should_sync {
            return;
        }
        let elapsed_ok = self
            .last_sync_attempt
            .lock()
            .ok()
            .map(|guard| {
                guard
                    .map(|t| t.elapsed() >= Duration::from_secs(FOCUS_SYNC_THROTTLE_SECS))
                    .unwrap_or(true)
            })
            .unwrap_or(true);
        if elapsed_ok {
            let _ = self.sync_now(app, false).await;
        }
    }

    pub async fn flush_before_exit(&self, app: &AppHandle, timeout: Duration) {
        let needs_flush = {
            let Ok(store) = self.store.lock() else {
                return;
            };
            let Ok(st) = store.get_sync_state() else {
                return;
            };
            st.account_sub.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
                && st.local_change_seq > st.last_synced_seq
                && st.last_sync_status != "auth_expired"
        };
        if !needs_flush {
            return;
        }
        let _ = tokio::time::timeout(timeout, self.sync_now(app, false)).await;
    }

    pub fn spawn_background_loop(self: &Arc<Self>, app: AppHandle) {
        let rx_opt = self
            .debounce_rx
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some(mut debounce_rx) = rx_opt else {
            return;
        };

        let engine = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            // Startup delay 3s
            tokio::time::sleep(Duration::from_secs(3)).await;
            if engine.shutdown.load(Ordering::SeqCst) {
                return;
            }
            if engine.should_auto_sync() {
                let _ = engine.sync_now(&app, false).await;
            }

            let mut debounce_deadline: Option<tokio::time::Instant> = None;
            let mut poll_tick = tokio::time::interval(Duration::from_secs(5));
            poll_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                if engine.shutdown.load(Ordering::SeqCst) {
                    return;
                }

                tokio::select! {
                    msg = debounce_rx.recv() => {
                        match msg {
                            Some(()) => {
                                debounce_deadline = Some(
                                    tokio::time::Instant::now() + Duration::from_secs(DEBOUNCE_SECS)
                                );
                            }
                            None => return,
                        }
                    }
                    _ = async {
                        match debounce_deadline {
                            Some(d) => tokio::time::sleep_until(d).await,
                            None => std::future::pending::<()>().await,
                        }
                    } => {
                        debounce_deadline = None;
                        if engine.should_auto_sync() {
                            let _ = engine.sync_now(&app, false).await;
                        }
                    }
                    _ = poll_tick.tick() => {
                        if let Some((interval_secs, status)) = engine.auto_sync_poll_params() {
                            if status == "auth_expired" {
                                continue;
                            }
                            let streak = engine.failure_streak.load(Ordering::SeqCst);
                            let required_wait = if streak > 0 {
                                let idx = ((streak - 1) as usize).min(BACKOFF_SECS.len() - 1);
                                Duration::from_secs(BACKOFF_SECS[idx])
                            } else {
                                Duration::from_secs(interval_secs.max(60) as u64)
                            };
                            let due = engine
                                .last_sync_attempt
                                .lock()
                                .ok()
                                .map(|g| g.map(|t| t.elapsed() >= required_wait).unwrap_or(true))
                                .unwrap_or(false);
                            if due {
                                let _ = engine.sync_now(&app, false).await;
                            }
                        }
                    }
                }
            }
        });
    }

    fn should_auto_sync(&self) -> bool {
        let Ok(store) = self.store.lock() else {
            return false;
        };
        let Ok(st) = store.get_sync_state() else {
            return false;
        };
        st.account_sub.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
            && st.auto_sync_enabled
            && st.last_sync_status != "auth_expired"
    }

    fn auto_sync_poll_params(&self) -> Option<(i64, String)> {
        let Ok(store) = self.store.lock() else {
            return None;
        };
        let Ok(st) = store.get_sync_state() else {
            return None;
        };
        if st.account_sub.as_deref().map(|s| !s.is_empty()).unwrap_or(false) && st.auto_sync_enabled
        {
            Some((st.sync_interval_secs, st.last_sync_status))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_login_error_status_does_not_misclassify_offline_or_cancel() {
        let offline = AuthError::Offline("network down".to_string());
        let cancel = AuthError::CancelledByUser("cancelled".to_string());
        let timeout = AuthError::Timeout("timeout".to_string());
        let invalid = AuthError::InvalidGrant("revoked".to_string());
        let proto = AuthError::ProtocolError("bad response".to_string());

        // Unbound account always remains signed_out
        assert_eq!(
            resolve_login_error_status(&offline, false, "signed_out"),
            "signed_out"
        );
        assert_eq!(
            resolve_login_error_status(&invalid, false, "signed_out"),
            "signed_out"
        );

        // Bound account: network failure -> offline (even if previously auth_expired)
        assert_eq!(
            resolve_login_error_status(&offline, true, "auth_expired"),
            "offline"
        );
        assert_eq!(
            resolve_login_error_status(&offline, true, "synced"),
            "offline"
        );

        // Bound account: cancel / timeout preserves prior state instead of forcing auth_expired
        assert_eq!(
            resolve_login_error_status(&cancel, true, "synced"),
            "synced"
        );
        assert_eq!(
            resolve_login_error_status(&timeout, true, "idle"),
            "idle"
        );
        assert_eq!(
            resolve_login_error_status(&cancel, true, "auth_expired"),
            "auth_expired"
        );

        // Bound account: only InvalidGrant (or prior auth_expired + protocol error) stays auth_expired
        assert_eq!(
            resolve_login_error_status(&invalid, true, "synced"),
            "auth_expired"
        );
        assert_eq!(
            resolve_login_error_status(&proto, true, "synced"),
            "error"
        );
        assert_eq!(
            resolve_login_error_status(&proto, true, "auth_expired"),
            "auth_expired"
        );
    }
}
