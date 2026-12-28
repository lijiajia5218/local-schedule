mod commands;
mod export_service;
mod google_auth;
mod google_drive;
mod sync_engine;
mod sync_merge;

pub use schedule_core::core_schedule;
pub use schedule_core::data_store;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use commands::NotificationDeliveryState;
use core_schedule::SyncDataUpdatedEvent;
use data_store::DataStore;
use sync_engine::SyncEngine;
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_notification::{NotificationExt, PermissionState};

/// Formats a `reqwest::Error` with its full `std::error::Error::source` chain for clear network diagnostics.
pub(crate) fn format_reqwest_error(err: &reqwest::Error) -> String {
    let mut parts = vec![err.to_string()];
    let mut cur = std::error::Error::source(err);
    while let Some(src) = cur {
        let s = src.to_string();
        if !s.is_empty() && !parts.iter().any(|p| p == &s) {
            parts.push(s);
        }
        cur = src.source();
    }
    parts.join(": ")
}

pub(crate) fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn hide_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

#[derive(Clone)]
struct ExitCoordinator {
    shutdown: Arc<AtomicBool>,
    exit_in_progress: Arc<AtomicBool>,
    exit_ready: Arc<AtomicBool>,
    sync_engine: Arc<SyncEngine>,
}

impl ExitCoordinator {
    fn request_graceful_exit(&self, app: &AppHandle) {
        self.shutdown.store(true, Ordering::SeqCst);
        if self.exit_ready.load(Ordering::SeqCst) {
            app.exit(0);
            return;
        }
        if self
            .exit_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let app_clone = app.clone();
            let engine = Arc::clone(&self.sync_engine);
            let exit_ready = Arc::clone(&self.exit_ready);
            tauri::async_runtime::spawn(async move {
                engine
                    .flush_before_exit(&app_clone, Duration::from_secs(3))
                    .await;
                exit_ready.store(true, Ordering::SeqCst);
                app_clone.exit(0);
            });
        }
    }
}

fn setup_tray(app: &AppHandle, exit_coord: ExitCoordinator) -> tauri::Result<()> {
    let show_item = MenuItemBuilder::with_id("show", "显示本地日程").build(app)?;
    let sync_item = MenuItemBuilder::with_id("sync_now", "立即同步").build(app)?;
    let update_item = MenuItemBuilder::with_id("check_update", "检查更新").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "退出本地日程").build(app)?;
    let separator = PredefinedMenuItem::separator(app)?;

    let menu = MenuBuilder::new(app)
        .items(&[&show_item, &sync_item, &separator, &update_item, &quit_item])
        .build()?;

    #[cfg(target_os = "macos")]
    let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
    #[cfg(not(target_os = "macos"))]
    let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .icon(tray_icon)
        .tooltip("本地日程")
        .menu(&menu);

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true).show_menu_on_left_click(true);
    }

    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.show_menu_on_left_click(false);
    }

    builder
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "show" => show_main_window(app),
            "sync_now" => {
                let _ = app.emit("tray-sync-now", ());
            }
            "check_update" => {
                show_main_window(app);
                let _ = app.emit("tray-check-update", ());
            }
            "quit" => {
                exit_coord.request_graceful_exit(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                #[cfg(not(target_os = "macos"))]
                show_main_window(tray.app_handle());
                #[cfg(target_os = "macos")]
                let _ = tray;
            }
        })
        .build(app)?;

    Ok(())
}

fn dispatch_due_reminders(app: &AppHandle) {
    let due_items = {
        let store_state = app.state::<Arc<Mutex<DataStore>>>();
        let Ok(store) = store_state.lock() else {
            return;
        };
        let now_local = chrono::Local::now().naive_local();
        match store.collect_due_memo_reminders(now_local) {
            Ok(items) => items,
            Err(_) => return,
        }
    };

    for item in due_items {
        let title = if item.lead_minutes == 0 {
            format!("备忘提醒 · {}", item.reminder_time)
        } else {
            format!("备忘提醒 · {} 分钟后 ({})", item.lead_minutes, item.reminder_time)
        };
        let body = item.content.clone();

        let delivery_err: Option<String> = match app.notification().permission_state() {
            Ok(PermissionState::Denied) => {
                Some("系统通知权限已被拒绝，请在系统设置中开启「本地日程」通知权限".to_string())
            }
            _ => match app.notification().builder().title(&title).body(&body).show() {
                Ok(_) => None,
                Err(e) => Some(format!("系统通知发送失败: {}", e)),
            },
        };

        if let Some(delivery_state) = app.try_state::<NotificationDeliveryState>() {
            if let Ok(mut guard) = delivery_state.last_error.lock() {
                *guard = delivery_err;
            }
        }

        // Notify open/visible frontend regardless of OS banner status
        let _ = app.emit("memo-reminder", &item);

        // Always record fired_key even if OS notification failed/denied to prevent 15s retry spam
        let store_state = app.state::<Arc<Mutex<DataStore>>>();
        if let Ok(store) = store_state.lock() {
            let _ = store.mark_memo_reminder_fired(&item.memo_id, &item.fired_key);
        };
    }
}

fn spawn_reminder_scheduler(app: AppHandle, shutdown: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        // Initial sweep shortly after startup so missed-within-60s reminders fire cleanly
        std::thread::sleep(Duration::from_secs(2));
        while !shutdown.load(Ordering::SeqCst) {
            dispatch_due_reminders(&app);
            for _ in 0..15 {
                if shutdown.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

fn spawn_external_change_observer(
    app: AppHandle,
    store: Arc<Mutex<DataStore>>,
    sync_engine: Arc<SyncEngine>,
    shutdown: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        while !shutdown.load(Ordering::SeqCst) {
            for _ in 0..3 {
                if shutdown.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            if shutdown.load(Ordering::SeqCst) {
                return;
            }

            let changed = {
                let Ok(mut guard) = store.lock() else {
                    continue;
                };
                match guard.poll_external_change_seq() {
                    Ok(Some(_seq)) => true,
                    Ok(None) | Err(_) => false,
                }
            };

            if changed {
                let _ = app.emit(
                    "sync-data-updated",
                    SyncDataUpdatedEvent {
                        applied_remote_count: 1,
                        synced_at: Utc::now().to_rfc3339(),
                    },
                );
                sync_engine.notify_local_change();
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = Arc::new(Mutex::new(
        DataStore::initialize().expect("初始化本地 SQLite 数据库失败"),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    let sync_engine = Arc::new(
        SyncEngine::new(Arc::clone(&store), Arc::clone(&shutdown))
            .expect("初始化 Google 同步引擎失败"),
    );

    let exit_coord = ExitCoordinator {
        shutdown: Arc::clone(&shutdown),
        exit_in_progress: Arc::new(AtomicBool::new(false)),
        exit_ready: Arc::new(AtomicBool::new(false)),
        sync_engine: Arc::clone(&sync_engine),
    };
    let exit_coord_tray = exit_coord.clone();
    let exit_coord_run = exit_coord.clone();
    let shutdown_setup = Arc::clone(&shutdown);
    let store_setup = Arc::clone(&store);
    let sync_engine_setup = Arc::clone(&sync_engine);

    let mut builder = tauri::Builder::default();

    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }));
    }

    let app = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(store)
        .manage(sync_engine)
        .manage(NotificationDeliveryState::default())
        .setup(move |app| {
            setup_tray(app.handle(), exit_coord_tray.clone())?;
            spawn_reminder_scheduler(app.handle().clone(), shutdown_setup.clone());
            spawn_external_change_observer(
                app.handle().clone(),
                store_setup.clone(),
                sync_engine_setup.clone(),
                shutdown_setup.clone(),
            );
            sync_engine_setup.spawn_background_loop(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    let close_to_tray = {
                        let store_state = window.app_handle().state::<Arc<Mutex<DataStore>>>();
                        store_state
                            .lock()
                            .ok()
                            .and_then(|s| s.get_settings().ok())
                            .map(|cfg| cfg.close_to_tray)
                            .unwrap_or(true)
                    };
                    if close_to_tray {
                        api.prevent_close();
                        hide_main_window(window.app_handle());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_week,
            commands::get_day,
            commands::list_date_activity,
            commands::upsert_focus,
            commands::delete_focus,
            commands::upsert_task,
            commands::delete_task,
            commands::upsert_memo,
            commands::delete_memo,
            commands::reorder_items,
            commands::list_persistent_goals,
            commands::upsert_persistent_goal,
            commands::transition_goal_status,
            commands::reorder_persistent_goals,
            commands::delete_persistent_goal,
            commands::move_task_to_date,
            commands::get_settings,
            commands::update_data_dir,
            commands::update_app_settings,
            commands::get_notification_delivery_error,
            commands::send_test_notification,
            commands::export_week_markdown,
            commands::export_json_backup,
            commands::restore_json_backup,
            commands::get_sync_status,
            commands::start_google_login,
            commands::cancel_google_login,
            commands::logout_google,
            commands::check_remote_sync_probe,
            commands::execute_first_sync,
            commands::trigger_sync_now,
            commands::update_sync_settings,
            commands::notify_window_focused,
            commands::open_sync_backups_dir,
            commands::get_mcp_config_info,
        ])
        .build(tauri::generate_context!())
        .expect("构建本地日程桌面应用失败");

    app.run(move |app_handle, event| {
        match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => {
                show_main_window(app_handle);
            }
            tauri::RunEvent::ExitRequested { api, .. } => {
                if !exit_coord_run.exit_ready.load(Ordering::SeqCst) {
                    api.prevent_exit();
                    exit_coord_run.request_graceful_exit(app_handle);
                }
            }
            tauri::RunEvent::Exit => {
                shutdown.store(true, Ordering::SeqCst);
            }
            _ => {}
        }
    });
}
