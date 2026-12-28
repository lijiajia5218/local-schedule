use std::fs;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, State};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;

use crate::core_schedule::{
    AppSettings, BackupPayload, DailyMemo, DailyTask, DateActivitySummary, DayBundle,
    FirstSyncProbeResult, FirstSyncStrategy, McpConfigInfo, PersistentGoal, SyncResultSummary,
    SyncStatusSnapshot, WeekBundle, WeeklyFocus,
};
use crate::data_store::DataStore;
use crate::export_service::{write_json_backup, write_week_markdown};
use crate::sync_engine::SyncEngine;

pub type StoreState<'a> = State<'a, Arc<Mutex<DataStore>>>;
pub type SyncEngineState<'a> = State<'a, Arc<SyncEngine>>;

pub struct NotificationDeliveryState {
    pub last_error: Mutex<Option<String>>,
}

impl Default for NotificationDeliveryState {
    fn default() -> Self {
        Self {
            last_error: Mutex::new(None),
        }
    }
}

#[tauri::command]
pub fn get_week(state: StoreState<'_>, date: String) -> Result<WeekBundle, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.get_week(&date)
}

#[tauri::command]
pub fn get_day(state: StoreState<'_>, date: String) -> Result<DayBundle, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.get_day(&date)
}

#[tauri::command]
pub fn list_date_activity(
    state: StoreState<'_>,
    start_date: String,
    end_date: String,
) -> Result<Vec<DateActivitySummary>, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.list_date_activity(&start_date, &end_date)
}

#[tauri::command]
pub fn upsert_focus(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: Option<String>,
    week_start: String,
    title: String,
    target_text: Option<String>,
    status_note: Option<String>,
    is_done: bool,
    sort_order: Option<i64>,
) -> Result<WeeklyFocus, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.upsert_focus(
            id,
            week_start,
            title,
            target_text,
            status_note,
            is_done,
            sort_order,
        )?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn delete_focus(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.delete_focus(&id)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn upsert_task(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: Option<String>,
    task_date: String,
    start_time: String,
    end_time: String,
    title: String,
    is_done: bool,
    sort_order: Option<i64>,
) -> Result<DailyTask, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.upsert_task(
            id,
            task_date,
            start_time,
            end_time,
            title,
            is_done,
            sort_order,
        )?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn reorder_items(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    kind: String,
    ordered_ids: Vec<String>,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.reorder_items(&kind, ordered_ids)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn delete_task(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.delete_task(&id)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn upsert_memo(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: Option<String>,
    memo_date: String,
    content: String,
    reminder_time: Option<String>,
    sort_order: Option<i64>,
) -> Result<DailyMemo, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.upsert_memo(id, memo_date, content, reminder_time, sort_order)?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn delete_memo(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.delete_memo(&id)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn list_persistent_goals(
    state: StoreState<'_>,
    status: Option<String>,
) -> Result<Vec<PersistentGoal>, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.list_persistent_goals(status.as_deref())
}

#[tauri::command]
pub fn upsert_persistent_goal(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: Option<String>,
    title: String,
    current_step: Option<i64>,
    total_steps: Option<i64>,
    target_text: Option<String>,
    note: Option<String>,
    status: Option<String>,
    sort_order: Option<i64>,
    started_at: Option<String>,
) -> Result<PersistentGoal, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.upsert_persistent_goal(
            id,
            title,
            current_step,
            total_steps,
            target_text,
            note,
            status,
            sort_order,
            started_at,
        )?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn transition_goal_status(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
    status: String,
) -> Result<PersistentGoal, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.transition_goal_status(&id, &status)?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn reorder_persistent_goals(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    ordered_ids: Vec<String>,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.reorder_persistent_goals(ordered_ids)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn delete_persistent_goal(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.delete_persistent_goal(&id)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn move_task_to_date(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    id: String,
    target_date: String,
    target_sort_order: Option<i64>,
) -> Result<DailyTask, String> {
    let saved = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.move_task_to_date(&id, target_date, target_sort_order)?
    };
    sync_engine.notify_local_change();
    Ok(saved)
}

#[tauri::command]
pub fn get_settings(state: StoreState<'_>) -> Result<AppSettings, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.get_settings()
}

#[tauri::command]
pub async fn update_data_dir(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    new_dir: String,
) -> Result<AppSettings, String> {
    let _sync_guard = sync_engine.sync_lock().lock().await;
    let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    store.update_data_dir(&new_dir)
}

#[tauri::command]
pub fn update_app_settings(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    reminder_lead_minutes: i64,
    close_to_tray: bool,
) -> Result<AppSettings, String> {
    let updated = {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.update_app_settings(reminder_lead_minutes, close_to_tray)?
    };
    sync_engine.notify_local_change();
    Ok(updated)
}

#[tauri::command]
pub fn get_notification_delivery_error(
    state: State<'_, NotificationDeliveryState>,
) -> Option<String> {
    state.last_error.lock().ok().and_then(|guard| guard.clone())
}

#[tauri::command]
pub fn send_test_notification(app: AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title("本地日程 · 测试通知")
        .body("如果您能看到这条系统横幅，说明桌面提醒通知已开启并工作正常。")
        .show()
        .map_err(|e| format!("触发测试通知失败: {}", e))
}

#[tauri::command]
pub fn export_week_markdown(state: StoreState<'_>, week_start: String) -> Result<String, String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    let week = store.get_week(&week_start)?;
    let active_goals = store.list_persistent_goals(Some("active"))?;
    write_week_markdown(&store.exports_dir(), &week, &active_goals)
}

#[tauri::command]
pub fn export_json_backup(state: StoreState<'_>) -> Result<(String, BackupPayload), String> {
    let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
    let payload = store.export_all()?;
    let path = write_json_backup(&store.exports_dir(), &payload)?;
    Ok((path, payload))
}

#[tauri::command]
pub fn restore_json_backup(
    state: StoreState<'_>,
    sync_engine: SyncEngineState<'_>,
    payload: BackupPayload,
) -> Result<(), String> {
    {
        let mut store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.restore_all(payload)?;
    }
    sync_engine.notify_local_change();
    Ok(())
}

#[tauri::command]
pub fn get_sync_status(sync_engine: SyncEngineState<'_>) -> Result<SyncStatusSnapshot, String> {
    sync_engine.get_status_snapshot()
}

#[tauri::command]
pub async fn start_google_login(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
) -> Result<SyncStatusSnapshot, String> {
    sync_engine.start_google_login(&app).await
}

#[tauri::command]
pub fn cancel_google_login(app: AppHandle, sync_engine: SyncEngineState<'_>) {
    sync_engine.cancel_google_login(&app);
}

#[tauri::command]
pub async fn logout_google(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
) -> Result<SyncStatusSnapshot, String> {
    sync_engine.logout_google(&app).await
}

#[tauri::command]
pub async fn check_remote_sync_probe(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
) -> Result<FirstSyncProbeResult, String> {
    sync_engine.check_remote_sync_probe(&app).await
}

#[tauri::command]
pub async fn execute_first_sync(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
    strategy: FirstSyncStrategy,
) -> Result<SyncResultSummary, String> {
    sync_engine.execute_first_sync(&app, strategy).await
}

#[tauri::command]
pub async fn trigger_sync_now(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
) -> Result<SyncResultSummary, String> {
    sync_engine.sync_now(&app, true).await
}

#[tauri::command]
pub fn update_sync_settings(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
    auto_sync_enabled: bool,
    sync_interval_secs: i64,
) -> Result<SyncStatusSnapshot, String> {
    sync_engine.update_sync_settings(&app, auto_sync_enabled, sync_interval_secs)
}

#[tauri::command]
pub async fn notify_window_focused(
    app: AppHandle,
    sync_engine: SyncEngineState<'_>,
) -> Result<(), String> {
    sync_engine.notify_window_focused(&app).await;
    Ok(())
}

#[tauri::command]
pub fn open_sync_backups_dir(app: AppHandle, state: StoreState<'_>) -> Result<(), String> {
    let backups_dir = {
        let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.backups_dir()
    };
    fs::create_dir_all(&backups_dir).map_err(|e| format!("创建同步备份目录失败: {}", e))?;
    app.opener()
        .open_path(backups_dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| format!("打开同步备份目录失败: {}", e))
}

#[tauri::command]
pub fn get_mcp_config_info(state: StoreState<'_>) -> Result<McpConfigInfo, String> {
    let data_dir = {
        let store = state.lock().map_err(|_| "获取数据库锁失败".to_string())?;
        store.get_settings()?.data_dir
    };

    let bin_name = if cfg!(windows) {
        "local-schedule-mcp.exe"
    } else {
        "local-schedule-mcp"
    };

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let resolved_path = if let Some(dir) = exe_dir {
        let sibling = dir.join(bin_name);
        if sibling.exists() {
            sibling
        } else if let Some(release_candidate) =
            dir.parent().map(|p| p.join("release").join(bin_name))
        {
            if release_candidate.exists() {
                release_candidate
            } else {
                sibling
            }
        } else {
            sibling
        }
    } else {
        std::path::PathBuf::from(bin_name)
    };

    let binary_exists = resolved_path.exists();
    let binary_path = resolved_path.to_string_lossy().to_string();
    let config_snippet = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": {
            "local-schedule": {
                "command": binary_path
            }
        }
    }))
    .map_err(|e| format!("生成 MCP 配置 JSON 失败: {}", e))?;

    Ok(McpConfigInfo {
        binary_path,
        binary_exists,
        data_dir,
        config_snippet,
    })
}
