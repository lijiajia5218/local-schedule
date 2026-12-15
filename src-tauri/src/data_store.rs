use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use chrono::NaiveDate;

use crate::core_schedule::{
    build_fired_key, is_reminder_due_at, parse_time_part, validate_goal_status,
    validate_goal_steps, week_end_of, week_start_of, AppSettings, BackupPayload, DailyMemo,
    DailyTask, DayBundle, DueMemoReminder, GoogleAccountProfile, PersistentGoal, SyncEntityCounts,
    SyncSnapshotV1, SyncStateRecord, SyncTombstone, SyncedSettings, WeekBundle, WeeklyFocus,
};

const CURRENT_SCHEMA_VERSION: i64 = 5;
const DEFAULT_REMINDER_LEAD_MINUTES: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplySyncedOutcome {
    Applied,
    StaleLocalSeq,
}

pub struct DataStore {
    data_dir: PathBuf,
    conn: Connection,
}

impl DataStore {
    pub fn initialize() -> Result<Self, String> {
        let default_dir = default_data_dir()?;
        let pointer_file = config_pointer_path()?;
        let data_dir = if pointer_file.exists() {
            let saved = fs::read_to_string(&pointer_file)
                .map(|s| PathBuf::from(s.trim()))
                .unwrap_or_else(|_| default_dir.clone());
            if saved.as_os_str().is_empty() {
                default_dir
            } else {
                saved
            }
        } else {
            default_dir
        };

        Self::open_at_dir(data_dir)
    }

    fn open_at_dir(data_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败: {}", e))?;
        let exports_dir = data_dir.join("exports");
        fs::create_dir_all(&exports_dir).map_err(|e| format!("创建导出目录失败: {}", e))?;

        let db_path = data_dir.join("data.sqlite");
        let conn = Connection::open(&db_path).map_err(|e| format!("打开数据库失败: {}", e))?;

        let mut store = Self { data_dir, conn };
        store.run_migrations()?;
        store.upsert_setting("data_dir", &store.data_dir.to_string_lossy())?;
        Ok(store)
    }

    #[allow(dead_code)]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn exports_dir(&self) -> PathBuf {
        self.data_dir.join("exports")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("data.sqlite")
    }

    fn run_migrations(&mut self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "
                CREATE TABLE IF NOT EXISTS schema_version (
                    version INTEGER NOT NULL
                );
                ",
            )
            .map_err(|e| format!("初始化 schema_version 失败: {}", e))?;

        let existing_version: Option<i64> = self
            .conn
            .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|e| format!("读取 schema_version 失败: {}", e))?;

        if existing_version.is_none() {
            self.conn
                .execute_batch(
                    "
                    CREATE TABLE IF NOT EXISTS weekly_focus (
                        id TEXT PRIMARY KEY,
                        week_start TEXT NOT NULL,
                        title TEXT NOT NULL,
                        target_text TEXT,
                        status_note TEXT,
                        is_done INTEGER NOT NULL DEFAULT 0,
                        sort_order INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_weekly_focus_week_start
                        ON weekly_focus(week_start);

                    CREATE TABLE IF NOT EXISTS daily_task (
                        id TEXT PRIMARY KEY,
                        task_date TEXT NOT NULL,
                        start_time TEXT NOT NULL,
                        end_time TEXT NOT NULL,
                        title TEXT NOT NULL,
                        is_done INTEGER NOT NULL DEFAULT 0,
                        sort_order INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_daily_task_date
                        ON daily_task(task_date);

                    CREATE TABLE IF NOT EXISTS daily_memo (
                        id TEXT PRIMARY KEY,
                        memo_date TEXT NOT NULL,
                        content TEXT NOT NULL,
                        reminder_time TEXT,
                        sort_order INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_daily_memo_date
                        ON daily_memo(memo_date);

                    CREATE TABLE IF NOT EXISTS memo_reminder_fired (
                        memo_id TEXT PRIMARY KEY,
                        fired_key TEXT NOT NULL,
                        fired_at TEXT NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS persistent_goal (
                        id TEXT PRIMARY KEY,
                        title TEXT NOT NULL,
                        current_step INTEGER,
                        total_steps INTEGER,
                        target_text TEXT,
                        note TEXT NOT NULL DEFAULT '',
                        status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'dropped')),
                        sort_order INTEGER NOT NULL DEFAULT 0,
                        started_at TEXT NOT NULL,
                        closed_at TEXT,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_persistent_goal_status_order
                        ON persistent_goal(status, sort_order);

                    CREATE TABLE IF NOT EXISTS settings (
                        key TEXT PRIMARY KEY,
                        value TEXT NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS sync_tombstone (
                        entity_type TEXT NOT NULL,
                        entity_id   TEXT NOT NULL,
                        deleted_at  TEXT NOT NULL,
                        PRIMARY KEY (entity_type, entity_id)
                    );
                    CREATE INDEX IF NOT EXISTS idx_sync_tombstone_deleted_at
                        ON sync_tombstone(deleted_at);

                    CREATE TABLE IF NOT EXISTS sync_state (
                        id                       INTEGER PRIMARY KEY CHECK (id = 1),
                        device_id                TEXT NOT NULL,
                        account_sub              TEXT,
                        last_synced_account_sub  TEXT,
                        account_email            TEXT,
                        account_name             TEXT,
                        account_avatar_url       TEXT,
                        auto_sync_enabled        INTEGER NOT NULL DEFAULT 1,
                        sync_interval_secs       INTEGER NOT NULL DEFAULT 300,
                        remote_file_id           TEXT,
                        remote_md5               TEXT,
                        remote_modified_time     TEXT,
                        remote_version           TEXT,
                        remote_revision          INTEGER NOT NULL DEFAULT 0,
                        local_change_seq         INTEGER NOT NULL DEFAULT 0,
                        last_synced_seq          INTEGER NOT NULL DEFAULT 0,
                        last_sync_at             TEXT,
                        last_sync_status         TEXT NOT NULL DEFAULT 'signed_out',
                        last_sync_error          TEXT,
                        reminder_lead_updated_at TEXT
                    );
                    ",
                )
                .map_err(|e| format!("执行数据库建表迁移失败: {}", e))?;

            let device_id = Uuid::new_v4().to_string();
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO sync_state (id, device_id, local_change_seq, last_synced_seq, last_sync_status)
                     VALUES (1, ?1, 0, 0, 'signed_out')",
                    params![device_id],
                )
                .map_err(|e| format!("初始化 sync_state 默认行失败: {}", e))?;

            self.conn
                .execute(
                    "INSERT INTO schema_version (version) VALUES (?1)",
                    params![CURRENT_SCHEMA_VERSION],
                )
                .map_err(|e| format!("写入 schema_version 失败: {}", e))?;
        } else {
            let mut version = existing_version.unwrap_or(1);

            if version < 2 {
                let has_sort_order = self.table_has_column("daily_task", "sort_order")?;
                if !has_sort_order {
                    self.conn
                        .execute(
                            "ALTER TABLE daily_task ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0",
                            [],
                        )
                        .map_err(|e| format!("升级 daily_task.sort_order 列失败: {}", e))?;
                }

                // Backfill sort_order per task_date preserving chronological order
                let ordered_rows: Vec<(String, String)> = {
                    let mut stmt = self
                        .conn
                        .prepare(
                            "SELECT id, task_date FROM daily_task
                             ORDER BY task_date ASC, start_time ASC, end_time ASC, created_at ASC",
                        )
                        .map_err(|e| format!("查询待办回填排序失败: {}", e))?;
                    let rows = stmt
                        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                        .map_err(|e| format!("读取待办排序数据失败: {}", e))?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| format!("解析待办排序数据失败: {}", e))?;
                    rows
                };

                let tx = self
                    .conn
                    .transaction()
                    .map_err(|e| format!("开启 v2 迁移事务失败: {}", e))?;
                let mut current_date = String::new();
                let mut idx: i64 = 0;
                for (task_id, task_date) in ordered_rows {
                    if task_date != current_date {
                        current_date = task_date;
                        idx = 0;
                    }
                    tx.execute(
                        "UPDATE daily_task SET sort_order = ?1 WHERE id = ?2",
                        params![idx, task_id],
                    )
                    .map_err(|e| format!("回填待办排序失败: {}", e))?;
                    idx += 1;
                }
                tx.execute("UPDATE schema_version SET version = 2", [])
                    .map_err(|e| format!("更新 v2 schema_version 失败: {}", e))?;
                tx.commit()
                    .map_err(|e| format!("提交 v2 迁移事务失败: {}", e))?;
                version = 2;
            }

            if version < 3 {
                let has_reminder_time = self.table_has_column("daily_memo", "reminder_time")?;
                if !has_reminder_time {
                    self.conn
                        .execute("ALTER TABLE daily_memo ADD COLUMN reminder_time TEXT", [])
                        .map_err(|e| format!("升级 daily_memo.reminder_time 列失败: {}", e))?;
                }

                self.conn
                    .execute_batch(
                        "
                        CREATE TABLE IF NOT EXISTS memo_reminder_fired (
                            memo_id TEXT PRIMARY KEY,
                            fired_key TEXT NOT NULL,
                            fired_at TEXT NOT NULL
                        );
                        ",
                    )
                    .map_err(|e| format!("创建 memo_reminder_fired 表失败: {}", e))?;

                self.conn
                    .execute("UPDATE schema_version SET version = 3", [])
                    .map_err(|e| format!("更新 v3 schema_version 失败: {}", e))?;
                version = 3;
            }

            if version < 4 {
                self.conn
                    .execute_batch(
                        "
                        CREATE TABLE IF NOT EXISTS sync_tombstone (
                            entity_type TEXT NOT NULL,
                            entity_id   TEXT NOT NULL,
                            deleted_at  TEXT NOT NULL,
                            PRIMARY KEY (entity_type, entity_id)
                        );
                        CREATE INDEX IF NOT EXISTS idx_sync_tombstone_deleted_at
                            ON sync_tombstone(deleted_at);

                        CREATE TABLE IF NOT EXISTS sync_state (
                            id                       INTEGER PRIMARY KEY CHECK (id = 1),
                            device_id                TEXT NOT NULL,
                            account_sub              TEXT,
                            last_synced_account_sub  TEXT,
                            account_email            TEXT,
                            account_name             TEXT,
                            account_avatar_url       TEXT,
                            auto_sync_enabled        INTEGER NOT NULL DEFAULT 1,
                            sync_interval_secs       INTEGER NOT NULL DEFAULT 300,
                            remote_file_id           TEXT,
                            remote_md5               TEXT,
                            remote_modified_time     TEXT,
                            remote_version           TEXT,
                            remote_revision          INTEGER NOT NULL DEFAULT 0,
                            local_change_seq         INTEGER NOT NULL DEFAULT 0,
                            last_synced_seq          INTEGER NOT NULL DEFAULT 0,
                            last_sync_at             TEXT,
                            last_sync_status         TEXT NOT NULL DEFAULT 'signed_out',
                            last_sync_error          TEXT,
                            reminder_lead_updated_at TEXT
                        );
                        ",
                    )
                    .map_err(|e| format!("执行 v4 同步表迁移失败: {}", e))?;

                let f_cnt: i64 = self
                    .conn
                    .query_row("SELECT COUNT(*) FROM weekly_focus", [], |r| r.get(0))
                    .unwrap_or(0);
                let t_cnt: i64 = self
                    .conn
                    .query_row("SELECT COUNT(*) FROM daily_task", [], |r| r.get(0))
                    .unwrap_or(0);
                let m_cnt: i64 = self
                    .conn
                    .query_row("SELECT COUNT(*) FROM daily_memo", [], |r| r.get(0))
                    .unwrap_or(0);
                let initial_seq: i64 = if f_cnt + t_cnt + m_cnt > 0 { 1 } else { 0 };
                let device_id = Uuid::new_v4().to_string();

                self.conn
                    .execute(
                        "INSERT OR IGNORE INTO sync_state (id, device_id, local_change_seq, last_synced_seq, last_sync_status)
                         VALUES (1, ?1, ?2, 0, 'signed_out')",
                        params![device_id, initial_seq],
                    )
                    .map_err(|e| format!("初始化 v4 sync_state 失败: {}", e))?;

                self.conn
                    .execute("UPDATE schema_version SET version = 4", [])
                    .map_err(|e| format!("更新 v4 schema_version 失败: {}", e))?;
                version = 4;
            }

            if version < 5 {
                self.conn
                    .execute_batch(
                        "
                        CREATE TABLE IF NOT EXISTS persistent_goal (
                            id TEXT PRIMARY KEY,
                            title TEXT NOT NULL,
                            current_step INTEGER,
                            total_steps INTEGER,
                            target_text TEXT,
                            note TEXT NOT NULL DEFAULT '',
                            status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'paused', 'done', 'dropped')),
                            sort_order INTEGER NOT NULL DEFAULT 0,
                            started_at TEXT NOT NULL,
                            closed_at TEXT,
                            created_at TEXT NOT NULL,
                            updated_at TEXT NOT NULL
                        );
                        CREATE INDEX IF NOT EXISTS idx_persistent_goal_status_order
                            ON persistent_goal(status, sort_order);
                        ",
                    )
                    .map_err(|e| format!("执行 v5 persistent_goal 建表迁移失败: {}", e))?;

                self.conn
                    .execute(
                        "UPDATE schema_version SET version = ?1",
                        params![CURRENT_SCHEMA_VERSION],
                    )
                    .map_err(|e| format!("更新 v5 schema_version 失败: {}", e))?;
            }
        }

        Ok(())
    }

    fn table_has_column(&self, table: &str, column: &str) -> Result<bool, String> {
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA table_info({})", table))
            .map_err(|e| format!("检查 {} 表结构失败: {}", table, e))?;
        let cols = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| format!("读取 {} 字段失败: {}", table, e))?;
        for col in cols {
            if col.map_err(|e| format!("解析字段名失败: {}", e))? == column {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn read_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .ok()
    }

    fn upsert_setting_tx(
        tx: &rusqlite::Transaction<'_>,
        key: &str,
        value: &str,
    ) -> Result<(), String> {
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(|e| format!("保存设置失败: {}", e))?;
        Ok(())
    }

    fn bump_local_change_seq_tx(tx: &rusqlite::Transaction<'_>) -> Result<(), String> {
        tx.execute(
            "UPDATE sync_state SET local_change_seq = local_change_seq + 1 WHERE id = 1",
            [],
        )
        .map_err(|e| format!("更新本地变更序号失败: {}", e))?;
        Ok(())
    }

    fn clear_tombstone_tx(
        tx: &rusqlite::Transaction<'_>,
        entity_type: &str,
        entity_id: &str,
    ) -> Result<(), String> {
        tx.execute(
            "DELETE FROM sync_tombstone WHERE entity_type = ?1 AND entity_id = ?2",
            params![entity_type, entity_id],
        )
        .map_err(|e| format!("清理同步墓碑失败: {}", e))?;
        Ok(())
    }

    fn record_tombstone_tx(
        tx: &rusqlite::Transaction<'_>,
        entity_type: &str,
        entity_id: &str,
        deleted_at: &str,
    ) -> Result<(), String> {
        tx.execute(
            "INSERT INTO sync_tombstone (entity_type, entity_id, deleted_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(entity_type, entity_id) DO UPDATE SET deleted_at = excluded.deleted_at",
            params![entity_type, entity_id, deleted_at],
        )
        .map_err(|e| format!("写入同步墓碑失败: {}", e))?;
        Ok(())
    }

    fn upsert_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|e| format!("保存设置失败: {}", e))?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings, String> {
        let version: i64 = self
            .conn
            .query_row("SELECT version FROM schema_version LIMIT 1", [], |row| {
                row.get(0)
            })
            .unwrap_or(CURRENT_SCHEMA_VERSION);

        let reminder_lead_minutes = self
            .read_setting("reminder_lead_minutes")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .map(|v| v.clamp(0, 1440))
            .unwrap_or(DEFAULT_REMINDER_LEAD_MINUTES);

        let close_to_tray = self
            .read_setting("close_to_tray")
            .map(|v| v.trim() != "false")
            .unwrap_or(true);

        Ok(AppSettings {
            data_dir: self.data_dir.to_string_lossy().to_string(),
            db_path: self.db_path().to_string_lossy().to_string(),
            exports_dir: self.exports_dir().to_string_lossy().to_string(),
            schema_version: version,
            reminder_lead_minutes,
            close_to_tray,
        })
    }

    pub fn update_app_settings(
        &mut self,
        reminder_lead_minutes: i64,
        close_to_tray: bool,
    ) -> Result<AppSettings, String> {
        if !(0..=1440).contains(&reminder_lead_minutes) {
            return Err("提前提醒时间需在 0 至 1440 分钟之间".to_string());
        }
        let prev_lead = self
            .read_setting("reminder_lead_minutes")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(DEFAULT_REMINDER_LEAD_MINUTES);
        let lead_changed = prev_lead != reminder_lead_minutes;
        let now = Utc::now().to_rfc3339();

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启更新设置事务失败: {}", e))?;
        Self::upsert_setting_tx(&tx, "reminder_lead_minutes", &reminder_lead_minutes.to_string())?;
        Self::upsert_setting_tx(
            &tx,
            "close_to_tray",
            if close_to_tray { "true" } else { "false" },
        )?;
        if lead_changed {
            tx.execute(
                "UPDATE sync_state SET reminder_lead_updated_at = ?1 WHERE id = 1",
                params![now],
            )
            .map_err(|e| format!("更新提醒设置同步时间戳失败: {}", e))?;
            Self::bump_local_change_seq_tx(&tx)?;
        }
        tx.commit().map_err(|e| format!("提交更新设置事务失败: {}", e))?;
        self.get_settings()
    }

    pub fn update_data_dir(&mut self, new_dir_raw: &str) -> Result<AppSettings, String> {
        let trimmed = new_dir_raw.trim();
        if trimmed.is_empty() {
            return Err("数据目录路径不能为空".to_string());
        }
        let target_dir = expand_tilde(trimmed);
        if target_dir == self.data_dir {
            return self.get_settings();
        }

        fs::create_dir_all(&target_dir).map_err(|e| format!("创建目标目录失败: {}", e))?;
        let target_exports = target_dir.join("exports");
        fs::create_dir_all(&target_exports).map_err(|e| format!("创建导出目录失败: {}", e))?;

        let old_db = self.db_path();
        let new_db = target_dir.join("data.sqlite");

        // Flush and close existing connection before relocating files.
        let placeholder = Connection::open_in_memory()
            .map_err(|e| format!("切换数据库连接失败: {}", e))?;
        let old_conn = std::mem::replace(&mut self.conn, placeholder);
        drop(old_conn);

        if old_db.exists() && !new_db.exists() {
            if fs::rename(&old_db, &new_db).is_err() {
                fs::copy(&old_db, &new_db)
                    .map_err(|e| format!("搬迁数据库文件失败: {}", e))?;
                let _ = fs::remove_file(&old_db);
            }
        }

        let old_exports = self.data_dir.join("exports");
        if old_exports.exists() {
            if let Ok(entries) = fs::read_dir(&old_exports) {
                for entry in entries.flatten() {
                    let src = entry.path();
                    if src.is_file() {
                        if let Some(name) = src.file_name() {
                            let dst = target_exports.join(name);
                            if !dst.exists() {
                                let _ = fs::copy(&src, &dst);
                            }
                        }
                    }
                }
            }
        }

        let old_backups = self.data_dir.join("backups");
        if old_backups.exists() {
            let target_backups = target_dir.join("backups");
            let _ = fs::create_dir_all(&target_backups);
            if let Ok(entries) = fs::read_dir(&old_backups) {
                for entry in entries.flatten() {
                    let src = entry.path();
                    if src.is_file() {
                        if let Some(name) = src.file_name() {
                            let dst = target_backups.join(name);
                            if !dst.exists() {
                                let _ = fs::copy(&src, &dst);
                            }
                        }
                    }
                }
            }
        }

        if let Ok(pointer_file) = config_pointer_path() {
            if let Some(parent) = pointer_file.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&pointer_file, target_dir.to_string_lossy().as_bytes());
        }

        let reopened = Self::open_at_dir(target_dir)?;
        *self = reopened;
        self.get_settings()
    }

    pub fn get_week(&self, any_date_in_week: &str) -> Result<WeekBundle, String> {
        let week_start = week_start_of(any_date_in_week)?;
        let week_end = week_end_of(&week_start)?;

        let mut focus_stmt = self
            .conn
            .prepare(
                "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                 FROM weekly_focus
                 WHERE week_start = ?1
                 ORDER BY sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询周重点待办失败: {}", e))?;

        let focuses = focus_stmt
            .query_map(params![&week_start], map_focus_row)
            .map_err(|e| format!("读取周重点待办失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析周重点待办失败: {}", e))?;

        let mut task_stmt = self
            .conn
            .prepare(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task
                 WHERE task_date >= ?1 AND task_date <= ?2
                 ORDER BY task_date ASC, sort_order ASC, start_time ASC, end_time ASC, created_at ASC",
            )
            .map_err(|e| format!("查询周任务失败: {}", e))?;

        let tasks = task_stmt
            .query_map(params![&week_start, &week_end], map_task_row)
            .map_err(|e| format!("读取周任务失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析周任务失败: {}", e))?;

        let mut memo_stmt = self
            .conn
            .prepare(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo
                 WHERE memo_date >= ?1 AND memo_date <= ?2
                 ORDER BY memo_date ASC, sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询周备忘失败: {}", e))?;

        let memos = memo_stmt
            .query_map(params![&week_start, &week_end], map_memo_row)
            .map_err(|e| format!("读取周备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析周备忘失败: {}", e))?;

        Ok(WeekBundle {
            week_start,
            week_end,
            focuses,
            tasks,
            memos,
        })
    }

    pub fn get_day(&self, date_str: &str) -> Result<DayBundle, String> {
        let mut task_stmt = self
            .conn
            .prepare(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task
                 WHERE task_date = ?1
                 ORDER BY sort_order ASC, start_time ASC, end_time ASC, created_at ASC",
            )
            .map_err(|e| format!("查询日任务失败: {}", e))?;

        let tasks = task_stmt
            .query_map(params![date_str], map_task_row)
            .map_err(|e| format!("读取日任务失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日任务失败: {}", e))?;

        let mut memo_stmt = self
            .conn
            .prepare(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo
                 WHERE memo_date = ?1
                 ORDER BY sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询日备忘失败: {}", e))?;

        let memos = memo_stmt
            .query_map(params![date_str], map_memo_row)
            .map_err(|e| format!("读取日备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日备忘失败: {}", e))?;

        Ok(DayBundle {
            date: date_str.to_string(),
            tasks,
            memos,
        })
    }

    pub fn upsert_focus(
        &mut self,
        id: Option<String>,
        week_start_input: String,
        title: String,
        target_text: Option<String>,
        status_note: Option<String>,
        is_done: bool,
        sort_order: Option<i64>,
    ) -> Result<WeeklyFocus, String> {
        let trimmed_title = title.trim().to_string();
        if trimmed_title.is_empty() {
            return Err("周重点待办任务名不能为空".to_string());
        }
        let week_start = week_start_of(&week_start_input)?;
        let now = Utc::now().to_rfc3339();
        let target_clean = target_text.and_then(|s| {
            let t = s.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        });
        let note_clean = status_note.and_then(|s| {
            let t = s.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        });

        let item_id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let existing_created: Option<String> = self
            .conn
            .query_row(
                "SELECT created_at FROM weekly_focus WHERE id = ?1",
                params![&item_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("查询重点待办失败: {}", e))?;

        let order_val = match sort_order {
            Some(v) => v,
            None => self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM weekly_focus WHERE week_start = ?1",
                    params![&week_start],
                    |row| row.get(0),
                )
                .unwrap_or(0),
        };

        let created_at = existing_created.unwrap_or_else(|| now.clone());
        let done_int: i64 = if is_done { 1 } else { 0 };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启周重点保存事务失败: {}", e))?;

        tx.execute(
            "INSERT INTO weekly_focus (id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                week_start = excluded.week_start,
                title = excluded.title,
                target_text = excluded.target_text,
                status_note = excluded.status_note,
                is_done = excluded.is_done,
                sort_order = excluded.sort_order,
                updated_at = excluded.updated_at",
            params![
                &item_id,
                &week_start,
                &trimmed_title,
                &target_clean,
                &note_clean,
                done_int,
                order_val,
                &created_at,
                &now
            ],
        )
        .map_err(|e| format!("保存周重点待办失败: {}", e))?;

        Self::clear_tombstone_tx(&tx, "focus", &item_id)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交周重点保存事务失败: {}", e))?;

        Ok(WeeklyFocus {
            id: item_id,
            week_start,
            title: trimmed_title,
            target_text: target_clean,
            status_note: note_clean,
            is_done,
            sort_order: order_val,
            created_at,
            updated_at: now,
        })
    }

    pub fn delete_focus(&mut self, id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启删除周重点事务失败: {}", e))?;
        tx.execute("DELETE FROM weekly_focus WHERE id = ?1", params![id])
            .map_err(|e| format!("删除周重点待办失败: {}", e))?;
        Self::record_tombstone_tx(&tx, "focus", id, &now)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交删除周重点事务失败: {}", e))?;
        Ok(())
    }

    pub fn upsert_task(
        &mut self,
        id: Option<String>,
        task_date: String,
        start_time_raw: String,
        end_time_raw: String,
        title: String,
        is_done: bool,
        sort_order: Option<i64>,
    ) -> Result<DailyTask, String> {
        let trimmed_title = title.trim().to_string();
        if trimmed_title.is_empty() {
            return Err("任务名不能为空".to_string());
        }

        let (start_time, start_min) = parse_time_part(&start_time_raw)?;
        let (end_time, end_min) = parse_time_part(&end_time_raw)?;
        if end_min <= start_min {
            return Err("结束时间必须晚于起始时间，且不支持跨天".to_string());
        }

        let now = Utc::now().to_rfc3339();
        let item_id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let existing: Option<(String, i64)> = self
            .conn
            .query_row(
                "SELECT created_at, sort_order FROM daily_task WHERE id = ?1",
                params![&item_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("查询日任务失败: {}", e))?;

        let (created_at, is_new) = match &existing {
            Some((c, _)) => (c.clone(), false),
            None => (now.clone(), true),
        };
        let done_int: i64 = if is_done { 1 } else { 0 };

        let (order_val, sibling_updates): (i64, Vec<(String, i64)>) = if let Some(explicit) = sort_order {
            (explicit, Vec::new())
        } else if let Some((_, existing_order)) = existing {
            (existing_order, Vec::new())
        } else {
            let siblings: Vec<(String, String, i64)> = {
                let mut stmt = self
                    .conn
                    .prepare(
                        "SELECT id, start_time, sort_order FROM daily_task
                         WHERE task_date = ?1
                         ORDER BY sort_order ASC, start_time ASC, end_time ASC, created_at ASC",
                    )
                    .map_err(|e| format!("查询当日待办顺序失败: {}", e))?;
                let rows = stmt
                    .query_map(params![&task_date], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                    .map_err(|e| format!("读取当日待办顺序失败: {}", e))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("解析当日待办顺序失败: {}", e))?;
                rows
            };

            let insert_pos = siblings
                .iter()
                .position(|(_, st, _)| st.as_str() > start_time.as_str())
                .unwrap_or(siblings.len());

            let mut updates = Vec::new();
            if is_new && insert_pos < siblings.len() {
                for (i, (sib_id, _, cur_order)) in siblings.iter().enumerate() {
                    let target_order = if i >= insert_pos {
                        (i + 1) as i64
                    } else {
                        i as i64
                    };
                    if target_order != *cur_order {
                        updates.push((sib_id.clone(), target_order));
                    }
                }
            }
            (insert_pos as i64, updates)
        };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启日任务保存事务失败: {}", e))?;

        for (sib_id, target_order) in sibling_updates {
            tx.execute(
                "UPDATE daily_task SET sort_order = ?1, updated_at = ?2 WHERE id = ?3",
                params![target_order, &now, sib_id],
            )
            .map_err(|e| format!("调整待办顺序失败: {}", e))?;
        }

        tx.execute(
            "INSERT INTO daily_task (id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                task_date = excluded.task_date,
                start_time = excluded.start_time,
                end_time = excluded.end_time,
                title = excluded.title,
                is_done = excluded.is_done,
                sort_order = excluded.sort_order,
                updated_at = excluded.updated_at",
            params![
                &item_id,
                &task_date,
                &start_time,
                &end_time,
                &trimmed_title,
                done_int,
                order_val,
                &created_at,
                &now
            ],
        )
        .map_err(|e| format!("保存日任务失败: {}", e))?;

        Self::clear_tombstone_tx(&tx, "task", &item_id)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交日任务保存事务失败: {}", e))?;

        Ok(DailyTask {
            id: item_id,
            task_date,
            start_time,
            end_time,
            title: trimmed_title,
            is_done,
            sort_order: order_val,
            created_at,
            updated_at: now,
        })
    }

    pub fn reorder_items(&mut self, kind: &str, ordered_ids: Vec<String>) -> Result<(), String> {
        let table = match kind {
            "focus" => "weekly_focus",
            "task" => "daily_task",
            "memo" => "daily_memo",
            "goal" => "persistent_goal",
            _ => return Err(format!("不支持的排序类型: {}", kind)),
        };

        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启拖拽排序事务失败: {}", e))?;

        let sql = format!(
            "UPDATE {} SET sort_order = ?1, updated_at = ?2 WHERE id = ?3",
            table
        );
        for (idx, item_id) in ordered_ids.iter().enumerate() {
            tx.execute(&sql, params![idx as i64, &now, item_id])
                .map_err(|e| format!("更新排序失败: {}", e))?;
        }
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit()
            .map_err(|e| format!("提交拖拽排序事务失败: {}", e))?;
        Ok(())
    }

    pub fn delete_task(&mut self, id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启删除日任务事务失败: {}", e))?;
        tx.execute("DELETE FROM daily_task WHERE id = ?1", params![id])
            .map_err(|e| format!("删除日任务失败: {}", e))?;
        Self::record_tombstone_tx(&tx, "task", id, &now)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交删除日任务事务失败: {}", e))?;
        Ok(())
    }

    pub fn upsert_memo(
        &mut self,
        id: Option<String>,
        memo_date: String,
        content: String,
        reminder_time: Option<String>,
        sort_order: Option<i64>,
    ) -> Result<DailyMemo, String> {
        let trimmed_content = content.trim().to_string();
        if trimmed_content.is_empty() {
            return Err("备忘内容不能为空".to_string());
        }

        let normalized_reminder: Option<String> = match reminder_time {
            Some(raw) => {
                let t = raw.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(parse_time_part(t)?.0)
                }
            }
            None => None,
        };

        let now = Utc::now().to_rfc3339();
        let item_id = id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let existing: Option<(String, String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT created_at, memo_date, reminder_time FROM daily_memo WHERE id = ?1",
                params![&item_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| format!("查询日备忘失败: {}", e))?;

        let order_val = match sort_order {
            Some(v) => v,
            None => self
                .conn
                .query_row(
                    "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM daily_memo WHERE memo_date = ?1",
                    params![&memo_date],
                    |row| row.get(0),
                )
                .unwrap_or(0),
        };

        let (created_at, should_clear_fired) = match &existing {
            Some((c, old_date, old_rt)) => {
                let schedule_changed = old_date != &memo_date || old_rt != &normalized_reminder;
                (c.clone(), schedule_changed)
            }
            None => (now.clone(), false),
        };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启日备忘保存事务失败: {}", e))?;

        tx.execute(
            "INSERT INTO daily_memo (id, memo_date, content, reminder_time, sort_order, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                memo_date = excluded.memo_date,
                content = excluded.content,
                reminder_time = excluded.reminder_time,
                sort_order = excluded.sort_order,
                updated_at = excluded.updated_at",
            params![
                &item_id,
                &memo_date,
                &trimmed_content,
                &normalized_reminder,
                order_val,
                &created_at,
                &now
            ],
        )
        .map_err(|e| format!("保存日备忘失败: {}", e))?;

        if should_clear_fired {
            tx.execute(
                "DELETE FROM memo_reminder_fired WHERE memo_id = ?1",
                params![&item_id],
            )
            .map_err(|e| format!("重置备忘提醒去重记录失败: {}", e))?;
        }

        Self::clear_tombstone_tx(&tx, "memo", &item_id)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交日备忘保存事务失败: {}", e))?;

        Ok(DailyMemo {
            id: item_id,
            memo_date,
            content: trimmed_content,
            reminder_time: normalized_reminder,
            sort_order: order_val,
            created_at,
            updated_at: now,
        })
    }

    pub fn delete_memo(&mut self, id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启删除日备忘事务失败: {}", e))?;
        tx.execute("DELETE FROM daily_memo WHERE id = ?1", params![id])
            .map_err(|e| format!("删除日备忘失败: {}", e))?;
        tx.execute("DELETE FROM memo_reminder_fired WHERE memo_id = ?1", params![id])
            .map_err(|e| format!("清理备忘去重记录失败: {}", e))?;
        Self::record_tombstone_tx(&tx, "memo", id, &now)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交删除日备忘事务失败: {}", e))?;
        Ok(())
    }

    pub fn list_persistent_goals(
        &self,
        status: Option<&str>,
    ) -> Result<Vec<PersistentGoal>, String> {
        if let Some(st) = status {
            validate_goal_status(st)?;
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at
                     FROM persistent_goal
                     WHERE status = ?1
                     ORDER BY sort_order ASC, created_at ASC",
                )
                .map_err(|e| format!("查询跨周目标失败: {}", e))?;
            let rows = stmt
                .query_map(params![st], map_goal_row)
                .map_err(|e| format!("读取跨周目标失败: {}", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析跨周目标失败: {}", e))?;
            return Ok(rows);
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at
                 FROM persistent_goal
                 ORDER BY CASE status WHEN 'active' THEN 0 WHEN 'paused' THEN 1 WHEN 'done' THEN 2 ELSE 3 END ASC, sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询全部跨周目标失败: {}", e))?;
        let rows = stmt
            .query_map([], map_goal_row)
            .map_err(|e| format!("读取全部跨周目标失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析全部跨周目标失败: {}", e))?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_persistent_goal(
        &mut self,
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
        let trimmed_title = title.trim().to_string();
        if trimmed_title.is_empty() {
            return Err("跨周目标标题不能为空".to_string());
        }
        let (norm_cur, norm_total) = validate_goal_steps(current_step, total_steps)?;
        let status_val = status.unwrap_or_else(|| "active".to_string());
        validate_goal_status(&status_val)?;

        let target_clean = target_text.and_then(|s| {
            let t = s.trim().to_string();
            if t.is_empty() { None } else { Some(t) }
        });
        let note_clean = note.unwrap_or_default().trim().to_string();

        let now = Utc::now().to_rfc3339();
        let item_id = id.unwrap_or_else(|| Uuid::new_v4().to_string());

        let existing: Option<(String, String, Option<String>, String, i64)> = self
            .conn
            .query_row(
                "SELECT created_at, started_at, closed_at, status, sort_order FROM persistent_goal WHERE id = ?1",
                params![&item_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(|e| format!("查询跨周目标失败: {}", e))?;

        let (created_at, final_started_at, final_closed_at, final_order) = match existing {
            Some((c, old_started, old_closed, old_status, old_order)) => {
                let s_at = started_at
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(old_started);
                let c_at = if status_val == "active" {
                    None
                } else if old_status == "active" || old_closed.is_none() {
                    Some(now.clone())
                } else {
                    old_closed
                };
                (c, s_at, c_at, sort_order.unwrap_or(old_order))
            }
            None => {
                let s_at = started_at
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| now.clone());
                let c_at = if status_val == "active" {
                    None
                } else {
                    Some(now.clone())
                };
                let order_val = match sort_order {
                    Some(v) => v,
                    None => self
                        .conn
                        .query_row(
                            "SELECT COALESCE(MAX(sort_order), -1) + 1 FROM persistent_goal WHERE status = ?1",
                            params![&status_val],
                            |row| row.get(0),
                        )
                        .unwrap_or(0),
                };
                (now.clone(), s_at, c_at, order_val)
            }
        };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启跨周目标保存事务失败: {}", e))?;

        tx.execute(
            "INSERT INTO persistent_goal (id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                current_step = excluded.current_step,
                total_steps = excluded.total_steps,
                target_text = excluded.target_text,
                note = excluded.note,
                status = excluded.status,
                sort_order = excluded.sort_order,
                started_at = excluded.started_at,
                closed_at = excluded.closed_at,
                updated_at = excluded.updated_at",
            params![
                &item_id,
                &trimmed_title,
                norm_cur,
                norm_total,
                &target_clean,
                &note_clean,
                &status_val,
                final_order,
                &final_started_at,
                &final_closed_at,
                &created_at,
                &now
            ],
        )
        .map_err(|e| format!("保存跨周目标失败: {}", e))?;

        Self::clear_tombstone_tx(&tx, "goal", &item_id)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交跨周目标保存事务失败: {}", e))?;

        Ok(PersistentGoal {
            id: item_id,
            title: trimmed_title,
            current_step: norm_cur,
            total_steps: norm_total,
            target_text: target_clean,
            note: note_clean,
            status: status_val,
            sort_order: final_order,
            started_at: final_started_at,
            closed_at: final_closed_at,
            created_at,
            updated_at: now,
        })
    }

    pub fn transition_goal_status(
        &mut self,
        id: &str,
        next_status: &str,
    ) -> Result<PersistentGoal, String> {
        validate_goal_status(next_status)?;
        let existing: PersistentGoal = self
            .conn
            .query_row(
                "SELECT id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at
                 FROM persistent_goal WHERE id = ?1",
                params![id],
                map_goal_row,
            )
            .optional()
            .map_err(|e| format!("查询跨周目标失败: {}", e))?
            .ok_or_else(|| format!("未找到跨周目标: {}", id))?;

        let now = Utc::now().to_rfc3339();
        let next_closed_at = if next_status == "active" {
            None
        } else {
            Some(now.clone())
        };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启目标状态切换事务失败: {}", e))?;

        tx.execute(
            "UPDATE persistent_goal SET status = ?1, closed_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![next_status, &next_closed_at, &now, id],
        )
        .map_err(|e| format!("更新跨周目标状态失败: {}", e))?;

        Self::clear_tombstone_tx(&tx, "goal", id)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交目标状态切换事务失败: {}", e))?;

        Ok(PersistentGoal {
            status: next_status.to_string(),
            closed_at: next_closed_at,
            updated_at: now,
            ..existing
        })
    }

    pub fn reorder_persistent_goals(&mut self, ordered_ids: Vec<String>) -> Result<(), String> {
        self.reorder_items("goal", ordered_ids)
    }

    pub fn delete_persistent_goal(&mut self, id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启删除跨周目标事务失败: {}", e))?;
        tx.execute("DELETE FROM persistent_goal WHERE id = ?1", params![id])
            .map_err(|e| format!("删除跨周目标失败: {}", e))?;
        Self::record_tombstone_tx(&tx, "goal", id, &now)?;
        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交删除跨周目标事务失败: {}", e))?;
        Ok(())
    }

    pub fn move_task_to_date(
        &mut self,
        id: &str,
        target_date: String,
        target_sort_order: Option<i64>,
    ) -> Result<DailyTask, String> {
        NaiveDate::parse_from_str(&target_date, "%Y-%m-%d")
            .map_err(|_| format!("无效目标日期格式「{}」，应为 YYYY-MM-DD", target_date))?;

        let existing: DailyTask = self
            .conn
            .query_row(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task WHERE id = ?1",
                params![id],
                map_task_row,
            )
            .optional()
            .map_err(|e| format!("查询待办失败: {}", e))?
            .ok_or_else(|| format!("未找到待办: {}", id))?;

        let now = Utc::now().to_rfc3339();

        let (order_val, sibling_updates): (i64, Vec<(String, i64)>) =
            if let Some(explicit) = target_sort_order {
                (explicit, Vec::new())
            } else {
                let siblings: Vec<(String, String, i64)> = {
                    let mut stmt = self
                        .conn
                        .prepare(
                            "SELECT id, start_time, sort_order FROM daily_task
                             WHERE task_date = ?1 AND id != ?2
                             ORDER BY sort_order ASC, start_time ASC, end_time ASC, created_at ASC",
                        )
                        .map_err(|e| format!("查询目标日期顺序失败: {}", e))?;
                    let rows = stmt
                        .query_map(params![&target_date, id], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })
                        .map_err(|e| format!("读取目标日期顺序失败: {}", e))?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|e| format!("解析目标日期顺序失败: {}", e))?;
                    rows
                };
                let insert_pos = siblings
                    .iter()
                    .position(|(_, st, _)| st.as_str() > existing.start_time.as_str())
                    .unwrap_or(siblings.len());
                let mut updates = Vec::new();
                for (i, (sib_id, _, cur_order)) in siblings.iter().enumerate() {
                    let target_order = if i >= insert_pos {
                        (i + 1) as i64
                    } else {
                        i as i64
                    };
                    if target_order != *cur_order {
                        updates.push((sib_id.clone(), target_order));
                    }
                }
                (insert_pos as i64, updates)
            };

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启跨天改期事务失败: {}", e))?;

        for (sib_id, sib_order) in sibling_updates {
            tx.execute(
                "UPDATE daily_task SET sort_order = ?1, updated_at = ?2 WHERE id = ?3",
                params![sib_order, &now, sib_id],
            )
            .map_err(|e| format!("更新目标日期排序失败: {}", e))?;
        }

        tx.execute(
            "UPDATE daily_task SET task_date = ?1, sort_order = ?2, updated_at = ?3 WHERE id = ?4",
            params![&target_date, order_val, &now, id],
        )
        .map_err(|e| format!("更新待办日期失败: {}", e))?;

        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交跨天改期事务失败: {}", e))?;

        Ok(DailyTask {
            task_date: target_date,
            sort_order: order_val,
            updated_at: now,
            ..existing
        })
    }

    pub fn collect_due_memo_reminders(
        &self,
        now_local: NaiveDateTime,
    ) -> Result<Vec<DueMemoReminder>, String> {
        let lead_minutes = self.get_settings()?.reminder_lead_minutes;
        let today = now_local.date().format("%Y-%m-%d").to_string();
        let tomorrow = (now_local.date() + chrono::Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();

        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.id, m.memo_date, m.reminder_time, m.content, f.fired_key
                 FROM daily_memo m
                 LEFT JOIN memo_reminder_fired f ON f.memo_id = m.id
                 WHERE m.memo_date IN (?1, ?2)
                   AND m.reminder_time IS NOT NULL
                   AND TRIM(m.reminder_time) <> ''
                 ORDER BY m.memo_date ASC, m.reminder_time ASC, m.sort_order ASC",
            )
            .map_err(|e| format!("查询待提醒备忘失败: {}", e))?;

        let rows = stmt
            .query_map(params![&today, &tomorrow], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })
            .map_err(|e| format!("读取待提醒备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析待提醒备忘失败: {}", e))?;

        let mut due = Vec::new();
        for (memo_id, memo_date, reminder_time, content, existing_fired_key) in rows {
            let expected_key = build_fired_key(&memo_date, &reminder_time, lead_minutes);
            // Must compare saved fired_key string, not merely memo_id existence,
            // so changing reminder_lead_minutes can re-arm eligible reminders.
            if existing_fired_key.as_deref() == Some(expected_key.as_str()) {
                continue;
            }
            if let Ok(true) =
                is_reminder_due_at(&memo_date, &reminder_time, lead_minutes, now_local)
            {
                due.push(DueMemoReminder {
                    memo_id,
                    memo_date,
                    reminder_time,
                    content,
                    lead_minutes,
                    fired_key: expected_key,
                });
            }
        }
        Ok(due)
    }

    pub fn mark_memo_reminder_fired(&self, memo_id: &str, fired_key: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO memo_reminder_fired (memo_id, fired_key, fired_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(memo_id) DO UPDATE SET
                    fired_key = excluded.fired_key,
                    fired_at = excluded.fired_at",
                params![memo_id, fired_key, now],
            )
            .map_err(|e| format!("写入备忘提醒去重记录失败: {}", e))?;
        Ok(())
    }

    pub fn export_all(&self) -> Result<BackupPayload, String> {
        let mut f_stmt = self
            .conn
            .prepare(
                "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                 FROM weekly_focus ORDER BY week_start ASC, sort_order ASC",
            )
            .map_err(|e| format!("导出周重点失败: {}", e))?;
        let weekly_focus = f_stmt
            .query_map([], map_focus_row)
            .map_err(|e| format!("读取周重点失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析周重点失败: {}", e))?;

        let mut t_stmt = self
            .conn
            .prepare(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task ORDER BY task_date ASC, sort_order ASC, start_time ASC",
            )
            .map_err(|e| format!("导出日任务失败: {}", e))?;
        let daily_task = t_stmt
            .query_map([], map_task_row)
            .map_err(|e| format!("读取日任务失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日任务失败: {}", e))?;

        let mut m_stmt = self
            .conn
            .prepare(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo ORDER BY memo_date ASC, sort_order ASC",
            )
            .map_err(|e| format!("导出日备忘失败: {}", e))?;
        let daily_memo = m_stmt
            .query_map([], map_memo_row)
            .map_err(|e| format!("读取日备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日备忘失败: {}", e))?;

        let persistent_goals = self.list_persistent_goals(None)?;

        Ok(BackupPayload {
            exported_at: Utc::now().to_rfc3339(),
            schema_version: CURRENT_SCHEMA_VERSION,
            weekly_focus,
            daily_task,
            daily_memo,
            persistent_goals,
        })
    }

    pub fn restore_all(&mut self, payload: BackupPayload) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启恢复事务失败: {}", e))?;

        let is_synced_bound: bool = tx
            .query_row("SELECT account_sub FROM sync_state WHERE id = 1", [], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()
            .ok()
            .flatten()
            .flatten()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);

        let collect_ids = |table: &str| -> Result<Vec<String>, String> {
            let mut stmt = tx
                .prepare(&format!("SELECT id FROM {}", table))
                .map_err(|e| format!("查询 {} 旧记录失败: {}", table, e))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| format!("读取 {} 旧记录失败: {}", table, e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析 {} 旧记录失败: {}", table, e))?;
            Ok(rows)
        };

        let old_focus_ids = collect_ids("weekly_focus")?;
        let old_task_ids = collect_ids("daily_task")?;
        let old_memo_ids = collect_ids("daily_memo")?;
        let old_goal_ids = collect_ids("persistent_goal")?;

        let new_focus_ids: HashSet<&str> =
            payload.weekly_focus.iter().map(|i| i.id.as_str()).collect();
        let new_task_ids: HashSet<&str> =
            payload.daily_task.iter().map(|i| i.id.as_str()).collect();
        let new_memo_ids: HashSet<&str> =
            payload.daily_memo.iter().map(|i| i.id.as_str()).collect();
        let new_goal_ids: HashSet<&str> =
            payload.persistent_goals.iter().map(|i| i.id.as_str()).collect();

        for old_id in old_focus_ids {
            if !new_focus_ids.contains(old_id.as_str()) {
                Self::record_tombstone_tx(&tx, "focus", &old_id, &now)?;
            }
        }
        for old_id in old_task_ids {
            if !new_task_ids.contains(old_id.as_str()) {
                Self::record_tombstone_tx(&tx, "task", &old_id, &now)?;
            }
        }
        for old_id in old_memo_ids {
            if !new_memo_ids.contains(old_id.as_str()) {
                Self::record_tombstone_tx(&tx, "memo", &old_id, &now)?;
            }
        }
        for old_id in old_goal_ids {
            if !new_goal_ids.contains(old_id.as_str()) {
                Self::record_tombstone_tx(&tx, "goal", &old_id, &now)?;
            }
        }

        tx.execute("DELETE FROM weekly_focus", [])
            .map_err(|e| format!("清空周重点失败: {}", e))?;
        tx.execute("DELETE FROM daily_task", [])
            .map_err(|e| format!("清空日任务失败: {}", e))?;
        tx.execute("DELETE FROM daily_memo", [])
            .map_err(|e| format!("清空日备忘失败: {}", e))?;
        tx.execute("DELETE FROM persistent_goal", [])
            .map_err(|e| format!("清空跨周目标失败: {}", e))?;
        tx.execute("DELETE FROM memo_reminder_fired", [])
            .map_err(|e| format!("清空提醒去重记录失败: {}", e))?;

        for item in payload.weekly_focus {
            let updated_at = if is_synced_bound {
                now.clone()
            } else {
                item.updated_at
            };
            tx.execute(
                "INSERT INTO weekly_focus (id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    item.id,
                    item.week_start,
                    item.title,
                    item.target_text,
                    item.status_note,
                    if item.is_done { 1 } else { 0 },
                    item.sort_order,
                    item.created_at,
                    updated_at
                ],
            )
            .map_err(|e| format!("恢复周重点失败: {}", e))?;
            Self::clear_tombstone_tx(&tx, "focus", &item.id)?;
        }

        for item in payload.daily_task {
            let updated_at = if is_synced_bound {
                now.clone()
            } else {
                item.updated_at
            };
            tx.execute(
                "INSERT INTO daily_task (id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    item.id,
                    item.task_date,
                    item.start_time,
                    item.end_time,
                    item.title,
                    if item.is_done { 1 } else { 0 },
                    item.sort_order,
                    item.created_at,
                    updated_at
                ],
            )
            .map_err(|e| format!("恢复日任务失败: {}", e))?;
            Self::clear_tombstone_tx(&tx, "task", &item.id)?;
        }

        for item in payload.daily_memo {
            let updated_at = if is_synced_bound {
                now.clone()
            } else {
                item.updated_at
            };
            tx.execute(
                "INSERT INTO daily_memo (id, memo_date, content, reminder_time, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    item.id,
                    item.memo_date,
                    item.content,
                    item.reminder_time,
                    item.sort_order,
                    item.created_at,
                    updated_at
                ],
            )
            .map_err(|e| format!("恢复日备忘失败: {}", e))?;
            Self::clear_tombstone_tx(&tx, "memo", &item.id)?;
        }

        for item in payload.persistent_goals {
            let updated_at = if is_synced_bound {
                now.clone()
            } else {
                item.updated_at
            };
            tx.execute(
                "INSERT INTO persistent_goal (id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    item.id,
                    item.title,
                    item.current_step,
                    item.total_steps,
                    item.target_text,
                    item.note,
                    item.status,
                    item.sort_order,
                    item.started_at,
                    item.closed_at,
                    item.created_at,
                    updated_at
                ],
            )
            .map_err(|e| format!("恢复跨周目标失败: {}", e))?;
            Self::clear_tombstone_tx(&tx, "goal", &item.id)?;
        }

        Self::bump_local_change_seq_tx(&tx)?;
        tx.commit().map_err(|e| format!("提交恢复事务失败: {}", e))?;
        Ok(())
    }

    pub fn count_business_records(&self) -> Result<SyncEntityCounts, String> {
        let weekly_focus: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM weekly_focus", [], |r| r.get(0))
            .map_err(|e| format!("统计周重点数量失败: {}", e))?;
        let daily_task: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM daily_task", [], |r| r.get(0))
            .map_err(|e| format!("统计日任务数量失败: {}", e))?;
        let daily_memo: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM daily_memo", [], |r| r.get(0))
            .map_err(|e| format!("统计日备忘数量失败: {}", e))?;
        let persistent_goal: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM persistent_goal", [], |r| r.get(0))
            .map_err(|e| format!("统计跨周目标数量失败: {}", e))?;
        Ok(SyncEntityCounts {
            weekly_focus: weekly_focus.max(0) as usize,
            daily_task: daily_task.max(0) as usize,
            daily_memo: daily_memo.max(0) as usize,
            persistent_goal: persistent_goal.max(0) as usize,
        })
    }

    pub fn get_sync_state(&self) -> Result<SyncStateRecord, String> {
        self.conn
            .query_row(
                "SELECT device_id, account_sub, last_synced_account_sub, account_email, account_name, account_avatar_url,
                        auto_sync_enabled, sync_interval_secs, remote_file_id, remote_md5, remote_modified_time,
                        remote_version, remote_revision, local_change_seq, last_synced_seq, last_sync_at,
                        last_sync_status, last_sync_error, reminder_lead_updated_at
                 FROM sync_state WHERE id = 1",
                [],
                |row| {
                    let auto_int: i64 = row.get(6)?;
                    Ok(SyncStateRecord {
                        device_id: row.get(0)?,
                        account_sub: row.get(1)?,
                        last_synced_account_sub: row.get(2)?,
                        account_email: row.get(3)?,
                        account_name: row.get(4)?,
                        account_avatar_url: row.get(5)?,
                        auto_sync_enabled: auto_int != 0,
                        sync_interval_secs: row.get(7)?,
                        remote_file_id: row.get(8)?,
                        remote_md5: row.get(9)?,
                        remote_modified_time: row.get(10)?,
                        remote_version: row.get(11)?,
                        remote_revision: row.get(12)?,
                        local_change_seq: row.get(13)?,
                        last_synced_seq: row.get(14)?,
                        last_sync_at: row.get(15)?,
                        last_sync_status: row.get(16)?,
                        last_sync_error: row.get(17)?,
                        reminder_lead_updated_at: row.get(18)?,
                    })
                },
            )
            .map_err(|e| format!("读取同步状态失败: {}", e))
    }

    pub fn set_account_bound(&mut self, profile: &GoogleAccountProfile) -> Result<SyncStateRecord, String> {
        self.conn
            .execute(
                "UPDATE sync_state SET
                    account_sub = ?1,
                    account_email = ?2,
                    account_name = ?3,
                    account_avatar_url = ?4,
                    last_sync_status = 'idle',
                    last_sync_error = NULL
                 WHERE id = 1",
                params![
                    &profile.sub,
                    &profile.email,
                    &profile.name,
                    &profile.avatar_url
                ],
            )
            .map_err(|e| format!("绑定账号状态失败: {}", e))?;
        self.get_sync_state()
    }

    pub fn clear_account_on_logout(&mut self) -> Result<SyncStateRecord, String> {
        self.conn
            .execute(
                "UPDATE sync_state SET
                    account_sub = NULL,
                    account_email = NULL,
                    account_name = NULL,
                    account_avatar_url = NULL,
                    remote_file_id = NULL,
                    remote_md5 = NULL,
                    remote_modified_time = NULL,
                    remote_version = NULL,
                    remote_revision = 0,
                    last_sync_at = NULL,
                    last_sync_status = 'signed_out',
                    last_sync_error = NULL
                 WHERE id = 1",
                [],
            )
            .map_err(|e| format!("清理账号同步状态失败: {}", e))?;
        self.get_sync_state()
    }

    pub fn update_sync_settings(
        &mut self,
        auto_sync_enabled: bool,
        sync_interval_secs: i64,
    ) -> Result<SyncStateRecord, String> {
        if !(60..=3600).contains(&sync_interval_secs) {
            return Err("自动同步间隔需在 60 至 3600 秒之间".to_string());
        }
        self.conn
            .execute(
                "UPDATE sync_state SET auto_sync_enabled = ?1, sync_interval_secs = ?2 WHERE id = 1",
                params![if auto_sync_enabled { 1 } else { 0 }, sync_interval_secs],
            )
            .map_err(|e| format!("更新自动同步配置失败: {}", e))?;
        self.get_sync_state()
    }

    pub fn set_sync_status(&self, status: &str, last_error: Option<&str>) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE sync_state SET last_sync_status = ?1, last_sync_error = ?2 WHERE id = 1",
                params![status, last_error],
            )
            .map_err(|e| format!("更新同步状态失败: {}", e))?;
        Ok(())
    }

    pub fn export_sync_snapshot(&self, device_name: &str) -> Result<(SyncSnapshotV1, i64), String> {
        let backup = self.export_all()?;
        let sync_state = self.get_sync_state()?;
        let settings = self.get_settings()?;

        let mut t_stmt = self
            .conn
            .prepare(
                "SELECT entity_type, entity_id, deleted_at
                 FROM sync_tombstone
                 ORDER BY entity_type ASC, entity_id ASC",
            )
            .map_err(|e| format!("查询同步墓碑失败: {}", e))?;
        let tombstones = t_stmt
            .query_map([], |row| {
                Ok(SyncTombstone {
                    entity_type: row.get(0)?,
                    entity_id: row.get(1)?,
                    deleted_at: row.get(2)?,
                })
            })
            .map_err(|e| format!("读取同步墓碑失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析同步墓碑失败: {}", e))?;

        let snapshot = SyncSnapshotV1 {
            format_version: 1,
            schema_version: CURRENT_SCHEMA_VERSION,
            revision: sync_state.remote_revision,
            exported_at: Utc::now().to_rfc3339(),
            device_id: sync_state.device_id,
            device_name: device_name.to_string(),
            weekly_focus: backup.weekly_focus,
            daily_task: backup.daily_task,
            daily_memo: backup.daily_memo,
            persistent_goals: backup.persistent_goals,
            tombstones,
            synced_settings: Some(SyncedSettings {
                reminder_lead_minutes: settings.reminder_lead_minutes,
                reminder_lead_updated_at: sync_state.reminder_lead_updated_at,
            }),
        };

        Ok((snapshot, sync_state.local_change_seq))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_synced_snapshot(
        &mut self,
        snapshot: &SyncSnapshotV1,
        changed_memo_ids: &[String],
        replace_business_data: bool,
        remote_file_id: Option<&str>,
        remote_md5: Option<&str>,
        remote_modified_time: Option<&str>,
        remote_version: Option<&str>,
        remote_revision: i64,
        synced_seq: i64,
        synced_at: &str,
        confirm_account_sub: Option<&str>,
    ) -> Result<ApplySyncedOutcome, String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("开启同步写库事务失败: {}", e))?;

        let current_local_seq: i64 = tx
            .query_row("SELECT local_change_seq FROM sync_state WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| format!("读取本地变更序号失败: {}", e))?;

        // Check before overwriting local tables so edits saved during sync network I/O are never clobbered.
        if replace_business_data && current_local_seq != synced_seq {
            return Ok(ApplySyncedOutcome::StaleLocalSeq);
        }

        if replace_business_data {
            tx.execute("DELETE FROM weekly_focus", [])
                .map_err(|e| format!("同步清理周重点失败: {}", e))?;
            tx.execute("DELETE FROM daily_task", [])
                .map_err(|e| format!("同步清理日任务失败: {}", e))?;
            tx.execute("DELETE FROM daily_memo", [])
                .map_err(|e| format!("同步清理日备忘失败: {}", e))?;
            tx.execute("DELETE FROM persistent_goal", [])
                .map_err(|e| format!("同步清理跨周目标失败: {}", e))?;
            tx.execute("DELETE FROM sync_tombstone", [])
                .map_err(|e| format!("同步清理墓碑表失败: {}", e))?;

            for item in &snapshot.weekly_focus {
                tx.execute(
                    "INSERT INTO weekly_focus (id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        item.id,
                        item.week_start,
                        item.title,
                        item.target_text,
                        item.status_note,
                        if item.is_done { 1 } else { 0 },
                        item.sort_order,
                        item.created_at,
                        item.updated_at
                    ],
                )
                .map_err(|e| format!("同步写入周重点失败: {}", e))?;
            }

            for item in &snapshot.daily_task {
                tx.execute(
                    "INSERT INTO daily_task (id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        item.id,
                        item.task_date,
                        item.start_time,
                        item.end_time,
                        item.title,
                        if item.is_done { 1 } else { 0 },
                        item.sort_order,
                        item.created_at,
                        item.updated_at
                    ],
                )
                .map_err(|e| format!("同步写入日任务失败: {}", e))?;
            }

            for item in &snapshot.daily_memo {
                tx.execute(
                    "INSERT INTO daily_memo (id, memo_date, content, reminder_time, sort_order, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        item.id,
                        item.memo_date,
                        item.content,
                        item.reminder_time,
                        item.sort_order,
                        item.created_at,
                        item.updated_at
                    ],
                )
                .map_err(|e| format!("同步写入日备忘失败: {}", e))?;
            }

            for item in &snapshot.persistent_goals {
                tx.execute(
                    "INSERT INTO persistent_goal (id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        item.id,
                        item.title,
                        item.current_step,
                        item.total_steps,
                        item.target_text,
                        item.note,
                        item.status,
                        item.sort_order,
                        item.started_at,
                        item.closed_at,
                        item.created_at,
                        item.updated_at
                    ],
                )
                .map_err(|e| format!("同步写入跨周目标失败: {}", e))?;
            }

            for tomb in &snapshot.tombstones {
                tx.execute(
                    "INSERT INTO sync_tombstone (entity_type, entity_id, deleted_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(entity_type, entity_id) DO UPDATE SET deleted_at = excluded.deleted_at",
                    params![tomb.entity_type, tomb.entity_id, tomb.deleted_at],
                )
                .map_err(|e| format!("同步写入墓碑表失败: {}", e))?;
            }

            for memo_id in changed_memo_ids {
                tx.execute(
                    "DELETE FROM memo_reminder_fired WHERE memo_id = ?1",
                    params![memo_id],
                )
                .map_err(|e| format!("清理同步备忘提醒去重失败: {}", e))?;
            }

            if let Some(cfg) = &snapshot.synced_settings {
                let lead = cfg.reminder_lead_minutes.clamp(0, 1440);
                Self::upsert_setting_tx(&tx, "reminder_lead_minutes", &lead.to_string())?;
                tx.execute(
                    "UPDATE sync_state SET reminder_lead_updated_at = ?1 WHERE id = 1",
                    params![cfg.reminder_lead_updated_at],
                )
                .map_err(|e| format!("更新同步提醒时间戳失败: {}", e))?;
            }
        }

        let next_status = if current_local_seq > synced_seq {
            "idle"
        } else {
            "synced"
        };

        tx.execute(
            "UPDATE sync_state SET
                remote_file_id = COALESCE(?1, remote_file_id),
                remote_md5 = ?2,
                remote_modified_time = ?3,
                remote_version = ?4,
                remote_revision = ?5,
                last_synced_seq = ?6,
                last_sync_at = ?7,
                last_sync_status = ?8,
                last_sync_error = NULL,
                last_synced_account_sub = COALESCE(?9, last_synced_account_sub)
             WHERE id = 1",
            params![
                remote_file_id,
                remote_md5,
                remote_modified_time,
                remote_version,
                remote_revision,
                synced_seq,
                synced_at,
                next_status,
                confirm_account_sub
            ],
        )
        .map_err(|e| format!("更新同步游标失败: {}", e))?;

        tx.commit().map_err(|e| format!("提交同步写库事务失败: {}", e))?;
        Ok(ApplySyncedOutcome::Applied)
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from(raw));
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

fn default_data_dir() -> Result<PathBuf, String> {
    let base = dirs::document_dir()
        .or_else(dirs::home_dir)
        .ok_or_else(|| "无法定位用户文档目录".to_string())?;
    Ok(base.join("本地日程"))
}

fn config_pointer_path() -> Result<PathBuf, String> {
    let base = dirs::config_dir()
        .or_else(dirs::home_dir)
        .ok_or_else(|| "无法定位应用配置目录".to_string())?;
    Ok(base.join("com.localschedule.app").join("data_dir.txt"))
}

fn map_focus_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WeeklyFocus> {
    let done_int: i64 = row.get(5)?;
    Ok(WeeklyFocus {
        id: row.get(0)?,
        week_start: row.get(1)?,
        title: row.get(2)?,
        target_text: row.get(3)?,
        status_note: row.get(4)?,
        is_done: done_int != 0,
        sort_order: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn map_task_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DailyTask> {
    let done_int: i64 = row.get(5)?;
    Ok(DailyTask {
        id: row.get(0)?,
        task_date: row.get(1)?,
        start_time: row.get(2)?,
        end_time: row.get(3)?,
        title: row.get(4)?,
        is_done: done_int != 0,
        sort_order: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

fn map_memo_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DailyMemo> {
    Ok(DailyMemo {
        id: row.get(0)?,
        memo_date: row.get(1)?,
        content: row.get(2)?,
        reminder_time: row.get(3)?,
        sort_order: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn map_goal_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PersistentGoal> {
    Ok(PersistentGoal {
        id: row.get(0)?,
        title: row.get(1)?,
        current_step: row.get(2)?,
        total_steps: row.get(3)?,
        target_text: row.get(4)?,
        note: row.get(5)?,
        status: row.get(6)?,
        sort_order: row.get(7)?,
        started_at: row.get(8)?,
        closed_at: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> (DataStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "local_schedule_test_{}_{}",
            name,
            Uuid::new_v4()
        ));
        let store = DataStore::open_at_dir(dir.clone()).expect("open temp DataStore");
        (store, dir)
    }

    #[test]
    fn test_crud_sorting_weekends_and_backup_restore() {
        let (mut store, dir) = temp_store("mvp");

        // Weekly focus
        let focus = store
            .upsert_focus(
                None,
                "2026-11-25".to_string(),
                "MVP 验收".to_string(),
                Some("1128".to_string()),
                Some("推进中".to_string()),
                false,
                None,
            )
            .unwrap();
        assert_eq!(focus.week_start, "2026-11-23");

        // Tasks added out of order on Sunday (weekend) should return sorted by start_time initially
        let t1 = store
            .upsert_task(
                None,
                "2026-11-29".to_string(),
                "19.30".to_string(),
                "20.30".to_string(),
                "周总结".to_string(),
                false,
                None,
            )
            .unwrap();
        let t2 = store
            .upsert_task(
                None,
                "2026-11-29".to_string(),
                "9".to_string(),
                "10".to_string(),
                "晨读".to_string(),
                true,
                None,
            )
            .unwrap();
        let m1 = store
            .upsert_memo(
                None,
                "2026-11-28".to_string(),
                "周六备忘".to_string(),
                Some("09:00".to_string()),
                None,
            )
            .unwrap();
        assert_eq!(m1.reminder_time.as_deref(), Some("09:00"));

        let week = store.get_week("2026-11-29").unwrap();
        assert_eq!(week.week_start, "2026-11-23");
        assert_eq!(week.focuses.len(), 1);
        assert_eq!(week.tasks.len(), 2);
        assert_eq!(week.tasks[0].start_time, "09:00");
        assert_eq!(week.tasks[1].start_time, "19:30");
        assert_eq!(week.memos.len(), 1);

        // Drag-reorder tasks persists custom order over chronological start_time
        store
            .reorder_items("task", vec![t1.id.clone(), t2.id.clone()])
            .unwrap();
        let reordered_week = store.get_week("2026-11-29").unwrap();
        assert_eq!(reordered_week.tasks[0].id, t1.id);
        assert_eq!(reordered_week.tasks[1].id, t2.id);

        // Reorder memos & focuses
        let m2 = store
            .upsert_memo(
                None,
                "2026-11-28".to_string(),
                "周六备忘2".to_string(),
                None,
                None,
            )
            .unwrap();
        store
            .reorder_items("memo", vec![m2.id.clone(), m1.id.clone()])
            .unwrap();
        let reordered_day = store.get_day("2026-11-28").unwrap();
        assert_eq!(reordered_day.memos[0].id, m2.id);
        assert_eq!(reordered_day.memos[1].id, m1.id);

        // Export & transactional restore
        let backup = store.export_all().unwrap();
        store.delete_focus(&focus.id).unwrap();
        assert_eq!(store.get_week("2026-11-23").unwrap().focuses.len(), 0);

        store.restore_all(backup).unwrap();
        assert_eq!(store.get_week("2026-11-23").unwrap().focuses.len(), 1);
        assert_eq!(store.get_week("2026-11-29").unwrap().tasks[0].id, t1.id);

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_v1_to_v2_migration_backfills_task_sort_order() {
        let dir = std::env::temp_dir().join(format!(
            "local_schedule_mig_{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("data.sqlite");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE schema_version (version INTEGER NOT NULL);
                INSERT INTO schema_version (version) VALUES (1);
                CREATE TABLE weekly_focus (
                    id TEXT PRIMARY KEY,
                    week_start TEXT NOT NULL,
                    title TEXT NOT NULL,
                    target_text TEXT,
                    status_note TEXT,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_task (
                    id TEXT PRIMARY KEY,
                    task_date TEXT NOT NULL,
                    start_time TEXT NOT NULL,
                    end_time TEXT NOT NULL,
                    title TEXT NOT NULL,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_memo (
                    id TEXT PRIMARY KEY,
                    memo_date TEXT NOT NULL,
                    content TEXT NOT NULL,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO daily_task VALUES ('late', '2026-11-25', '15:00', '16:00', '下午', 0, '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z');
                INSERT INTO daily_task VALUES ('early', '2026-11-25', '09:00', '10:00', '上午', 0, '2026-11-25T02:00:00Z', '2026-11-25T02:00:00Z');
                INSERT INTO daily_memo VALUES ('old-memo', '2026-11-25', '历史带@9:00原文', 0, '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z');
                ",
            )
            .unwrap();
        }

        let store = DataStore::open_at_dir(dir.clone()).unwrap();
        assert_eq!(store.get_settings().unwrap().schema_version, 5);
        let day = store.get_day("2026-11-25").unwrap();
        assert_eq!(day.tasks.len(), 2);
        assert_eq!(day.tasks[0].id, "early");
        assert_eq!(day.tasks[0].sort_order, 0);
        assert_eq!(day.tasks[1].id, "late");
        assert_eq!(day.tasks[1].sort_order, 1);
        assert_eq!(day.memos.len(), 1);
        assert_eq!(day.memos[0].content, "历史带@9:00原文");
        assert_eq!(day.memos[0].reminder_time, None);

        // Re-opening migrated DB must be idempotent
        drop(store);
        let reopened = DataStore::open_at_dir(dir.clone()).unwrap();
        assert_eq!(reopened.get_settings().unwrap().schema_version, 5);
        assert_eq!(reopened.get_day("2026-11-25").unwrap().memos[0].reminder_time, None);
        let sync_state = reopened.get_sync_state().unwrap();
        assert_eq!(sync_state.local_change_seq, 1);
        assert_eq!(sync_state.last_synced_seq, 0);

        drop(reopened);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_v2_to_v3_migration_is_idempotent() {
        let dir = std::env::temp_dir().join(format!(
            "local_schedule_mig_v2_v3_{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("data.sqlite");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE schema_version (version INTEGER NOT NULL);
                INSERT INTO schema_version (version) VALUES (2);
                CREATE TABLE weekly_focus (
                    id TEXT PRIMARY KEY,
                    week_start TEXT NOT NULL,
                    title TEXT NOT NULL,
                    target_text TEXT,
                    status_note TEXT,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_task (
                    id TEXT PRIMARY KEY,
                    task_date TEXT NOT NULL,
                    start_time TEXT NOT NULL,
                    end_time TEXT NOT NULL,
                    title TEXT NOT NULL,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_memo (
                    id TEXT PRIMARY KEY,
                    memo_date TEXT NOT NULL,
                    content TEXT NOT NULL,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO daily_memo VALUES ('m-v2', '2026-11-27', '老数据 @10:00', 0, '2026-11-27T00:00:00Z', '2026-11-27T00:00:00Z');
                ",
            )
            .unwrap();
        }

        let store = DataStore::open_at_dir(dir.clone()).unwrap();
        let cfg = store.get_settings().unwrap();
        assert_eq!(cfg.schema_version, 5);
        assert_eq!(cfg.reminder_lead_minutes, 10);
        assert!(cfg.close_to_tray);
        let day = store.get_day("2026-11-27").unwrap();
        assert_eq!(day.memos[0].reminder_time, None);

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_v3_to_v4_migration_tombstones_siblings_and_restore_sync() {
        let dir = std::env::temp_dir().join(format!(
            "local_schedule_mig_v3_v4_{}",
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("data.sqlite");

        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE schema_version (version INTEGER NOT NULL);
                INSERT INTO schema_version (version) VALUES (3);
                CREATE TABLE weekly_focus (
                    id TEXT PRIMARY KEY,
                    week_start TEXT NOT NULL,
                    title TEXT NOT NULL,
                    target_text TEXT,
                    status_note TEXT,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_task (
                    id TEXT PRIMARY KEY,
                    task_date TEXT NOT NULL,
                    start_time TEXT NOT NULL,
                    end_time TEXT NOT NULL,
                    title TEXT NOT NULL,
                    is_done INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE daily_memo (
                    id TEXT PRIMARY KEY,
                    memo_date TEXT NOT NULL,
                    content TEXT NOT NULL,
                    reminder_time TEXT,
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );
                CREATE TABLE memo_reminder_fired (
                    memo_id TEXT PRIMARY KEY,
                    fired_key TEXT NOT NULL,
                    fired_at TEXT NOT NULL
                );
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                INSERT INTO daily_task VALUES ('late-task', '2026-12-01', '14:00', '15:00', '下午评审', 0, 0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
                ",
            )
            .unwrap();
        }

        let mut store = DataStore::open_at_dir(dir.clone()).unwrap();
        assert_eq!(store.get_settings().unwrap().schema_version, 5);
        let init_sync = store.get_sync_state().unwrap();
        assert_eq!(init_sync.local_change_seq, 1);
        assert_eq!(init_sync.last_synced_seq, 0);

        // Inserting earlier task updates sibling sort_order AND updated_at
        let early = store
            .upsert_task(
                None,
                "2026-12-01".to_string(),
                "09:00".to_string(),
                "10:00".to_string(),
                "晨会".to_string(),
                false,
                None,
            )
            .unwrap();
        let day = store.get_day("2026-12-01").unwrap();
        assert_eq!(day.tasks.len(), 2);
        assert_eq!(day.tasks[0].id, early.id);
        assert_eq!(day.tasks[1].id, "late-task");
        assert_eq!(day.tasks[1].sort_order, 1);
        assert_ne!(day.tasks[1].updated_at, "2026-12-01T00:00:00Z");

        // Delete creates tombstone and bumps local_change_seq; upsert with same id clears tombstone
        let seq_before_del = store.get_sync_state().unwrap().local_change_seq;
        store.delete_task(&early.id).unwrap();
        let (snap, seq_after_del) = store.export_sync_snapshot("Mac").unwrap();
        assert_eq!(seq_after_del, seq_before_del + 1);
        assert!(snap
            .tombstones
            .iter()
            .any(|t| t.entity_type == "task" && t.entity_id == early.id));

        store
            .upsert_task(
                Some(early.id.clone()),
                "2026-12-01".to_string(),
                "09:00".to_string(),
                "10:00".to_string(),
                "晨会重建".to_string(),
                false,
                None,
            )
            .unwrap();
        let (snap_rebuilt, _) = store.export_sync_snapshot("Mac").unwrap();
        assert!(!snap_rebuilt
            .tombstones
            .iter()
            .any(|t| t.entity_type == "task" && t.entity_id == early.id));

        // Bound account + restore_all generates tombstones for removed records and refreshes updated_at
        store
            .set_account_bound(&GoogleAccountProfile {
                sub: "sub-1".to_string(),
                email: "a@example.com".to_string(),
                name: "User A".to_string(),
                avatar_url: None,
            })
            .unwrap();
        let old_backup = BackupPayload {
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            schema_version: 3,
            weekly_focus: vec![],
            daily_task: vec![DailyTask {
                id: "restored-only".to_string(),
                task_date: "2026-12-01".to_string(),
                start_time: "11:00".to_string(),
                end_time: "12:00".to_string(),
                title: "旧备份恢复".to_string(),
                is_done: false,
                sort_order: 0,
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
            }],
            daily_memo: vec![],
            persistent_goals: vec![],
        };
        store.restore_all(old_backup).unwrap();
        let (post_restore, _) = store.export_sync_snapshot("Mac").unwrap();
        assert_eq!(post_restore.daily_task.len(), 1);
        assert_ne!(post_restore.daily_task[0].updated_at, "2026-01-01T00:00:00Z");
        assert!(post_restore
            .tombstones
            .iter()
            .any(|t| t.entity_id == "late-task"));
        assert!(post_restore
            .tombstones
            .iter()
            .any(|t| t.entity_id == early.id));

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_due_memo_reminders_cross_midnight_dedup_key_and_lifecycle() {
        let (mut store, dir) = temp_store("reminders");
        let dt = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();

        // Create today reminder (09:00) and tomorrow midnight-crossing reminder (00:05)
        let m_today = store
            .upsert_memo(
                None,
                "2026-11-27".to_string(),
                "早会".to_string(),
                Some("9:00".to_string()),
                None,
            )
            .unwrap();
        let m_next = store
            .upsert_memo(
                None,
                "2026-11-28".to_string(),
                "深夜发布".to_string(),
                Some("00:05".to_string()),
                None,
            )
            .unwrap();

        // 1. Default lead=10 -> cross-midnight triggers at 23:55
        let due_cross = store
            .collect_due_memo_reminders(dt("2026-11-27 23:55:10"))
            .unwrap();
        assert_eq!(due_cross.len(), 1);
        assert_eq!(due_cross[0].memo_id, m_next.id);

        // 2. Lead=0 on-time tolerance (09:00:08)
        store.update_app_settings(0, true).unwrap();
        let due_ontime = store
            .collect_due_memo_reminders(dt("2026-11-27 09:00:08"))
            .unwrap();
        assert_eq!(due_ontime.len(), 1);
        assert_eq!(due_ontime[0].memo_id, m_today.id);

        // Fire once at lead=0
        store
            .mark_memo_reminder_fired(&due_ontime[0].memo_id, &due_ontime[0].fired_key)
            .unwrap();

        // Same lead=0 -> deduped
        assert!(store
            .collect_due_memo_reminders(dt("2026-11-27 09:00:30"))
            .unwrap()
            .is_empty());

        // Editing content or reordering must NOT clear fired state
        store
            .upsert_memo(
                Some(m_today.id.clone()),
                "2026-11-27".to_string(),
                "早会（补充材料）".to_string(),
                Some("09:00".to_string()),
                Some(m_today.sort_order),
            )
            .unwrap();
        store.reorder_items("memo", vec![m_today.id.clone()]).unwrap();
        assert!(store
            .collect_due_memo_reminders(dt("2026-11-27 09:00:40"))
            .unwrap()
            .is_empty());

        // Changing lead_minutes changes expected fired_key -> re-arms when in window!
        store.update_app_settings(15, true).unwrap();
        let due_new_lead = store
            .collect_due_memo_reminders(dt("2026-11-27 08:50:00"))
            .unwrap();
        assert_eq!(due_new_lead.len(), 1);
        assert_eq!(due_new_lead[0].fired_key, "2026-11-27|09:00|15");
        store
            .mark_memo_reminder_fired(&due_new_lead[0].memo_id, &due_new_lead[0].fired_key)
            .unwrap();

        // Removing reminder_time clears dedup; re-adding same time allows firing again
        store
            .upsert_memo(
                Some(m_today.id.clone()),
                "2026-11-27".to_string(),
                "早会".to_string(),
                None,
                Some(m_today.sort_order),
            )
            .unwrap();
        store
            .upsert_memo(
                Some(m_today.id.clone()),
                "2026-11-27".to_string(),
                "早会".to_string(),
                Some("09:00".to_string()),
                Some(m_today.sort_order),
            )
            .unwrap();
        let rearmed = store
            .collect_due_memo_reminders(dt("2026-11-27 08:51:00"))
            .unwrap();
        assert_eq!(rearmed.len(), 1);

        // Backup restore clears dedup log cleanly
        let backup = store.export_all().unwrap();
        store
            .mark_memo_reminder_fired(&rearmed[0].memo_id, &rearmed[0].fired_key)
            .unwrap();
        store.restore_all(backup).unwrap();
        assert_eq!(
            store
                .collect_due_memo_reminders(dt("2026-11-27 08:52:00"))
                .unwrap()
                .len(),
            1
        );

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_apply_synced_snapshot_aborts_when_local_seq_advanced() {
        let (mut store, dir) = temp_store("sync_stale_seq");
        store
            .set_account_bound(&GoogleAccountProfile {
                sub: "sub-1".to_string(),
                email: "a@example.com".to_string(),
                name: "User A".to_string(),
                avatar_url: None,
            })
            .unwrap();

        let m1 = store
            .upsert_memo(
                None,
                "2026-12-01".to_string(),
                "初始备忘".to_string(),
                None,
                None,
            )
            .unwrap();

        // Sync snapshots local state at seq1, then network I/O happens while user saves m2 & edits m1.
        let (mut stale_merged, seq1) = store.export_sync_snapshot("Mac").unwrap();
        stale_merged.revision = 2;
        stale_merged.daily_memo.push(DailyMemo {
            id: "remote-memo".to_string(),
            memo_date: "2026-12-01".to_string(),
            content: "另一设备同步来的备忘".to_string(),
            reminder_time: None,
            sort_order: 1,
            created_at: "2026-12-01T01:00:00Z".to_string(),
            updated_at: "2026-12-01T01:00:00Z".to_string(),
        });

        let m2 = store
            .upsert_memo(
                None,
                "2026-12-01".to_string(),
                "同步期间刚保存的备忘".to_string(),
                None,
                None,
            )
            .unwrap();
        store
            .upsert_memo(
                Some(m1.id.clone()),
                "2026-12-01".to_string(),
                "同步期间修改的初始备忘".to_string(),
                None,
                Some(m1.sort_order),
            )
            .unwrap();

        let outcome = store
            .apply_synced_snapshot(
                &stale_merged,
                &["remote-memo".to_string()],
                true,
                Some("file-1"),
                Some("md5-1"),
                Some("2026-12-01T02:00:00Z"),
                Some("1"),
                2,
                seq1,
                "2026-12-01T02:00:01Z",
                Some("sub-1"),
            )
            .unwrap();
        assert_eq!(outcome, ApplySyncedOutcome::StaleLocalSeq);

        // Concurrent local edits must be completely preserved and sync cursor must not advance.
        let day = store.get_day("2026-12-01").unwrap();
        let contents: Vec<&str> = day.memos.iter().map(|m| m.content.as_str()).collect();
        assert!(contents.contains(&"同步期间修改的初始备忘"));
        assert!(contents.contains(&"同步期间刚保存的备忘"));
        assert!(!contents.contains(&"另一设备同步来的备忘"));
        let st_after_abort = store.get_sync_state().unwrap();
        assert!(st_after_abort.local_change_seq > seq1);
        assert_eq!(st_after_abort.last_synced_seq, 0);
        assert_eq!(st_after_abort.remote_file_id, None);

        // When replace_business_data is false, metadata still updates and status stays idle so new edits sync next.
        let outcome_no_replace = store
            .apply_synced_snapshot(
                &stale_merged,
                &[],
                false,
                Some("file-1"),
                Some("md5-1"),
                Some("2026-12-01T02:00:00Z"),
                Some("1"),
                2,
                seq1,
                "2026-12-01T02:00:01Z",
                Some("sub-1"),
            )
            .unwrap();
        assert_eq!(outcome_no_replace, ApplySyncedOutcome::Applied);
        let st_no_replace = store.get_sync_state().unwrap();
        assert_eq!(st_no_replace.last_sync_status, "idle");
        assert_eq!(st_no_replace.last_synced_seq, seq1);
        assert!(store
            .get_day("2026-12-01")
            .unwrap()
            .memos
            .iter()
            .any(|m| m.id == m2.id));

        // Retry with fresh local_seq applies cleanly when no concurrent edits occur.
        let (mut fresh_merged, seq2) = store.export_sync_snapshot("Mac").unwrap();
        fresh_merged.revision = 3;
        fresh_merged.daily_memo.push(DailyMemo {
            id: "remote-memo".to_string(),
            memo_date: "2026-12-01".to_string(),
            content: "另一设备同步来的备忘".to_string(),
            reminder_time: None,
            sort_order: 2,
            created_at: "2026-12-01T01:00:00Z".to_string(),
            updated_at: "2026-12-01T01:00:00Z".to_string(),
        });
        let outcome_retry = store
            .apply_synced_snapshot(
                &fresh_merged,
                &["remote-memo".to_string()],
                true,
                Some("file-1"),
                Some("md5-2"),
                Some("2026-12-01T02:01:00Z"),
                Some("2"),
                3,
                seq2,
                "2026-12-01T02:01:01Z",
                Some("sub-1"),
            )
            .unwrap();
        assert_eq!(outcome_retry, ApplySyncedOutcome::Applied);
        let final_day = store.get_day("2026-12-01").unwrap();
        assert_eq!(final_day.memos.len(), 3);
        assert_eq!(store.get_sync_state().unwrap().last_sync_status, "synced");

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_persistent_goals_lifecycle_tombstone_and_move_task() {
        let (mut store, dir) = temp_store("goals_and_move");

        let g1 = store
            .upsert_persistent_goal(
                None,
                "精读三篇论文".to_string(),
                Some(1),
                Some(3),
                Some("12/25前".to_string()),
                Some("已完成第一篇".to_string()),
                None,
                None,
                None,
            )
            .unwrap();
        assert_eq!(g1.status, "active");
        assert_eq!(g1.closed_at, None);
        assert_eq!(g1.current_step, Some(1));
        assert_eq!(g1.total_steps, Some(3));

        // Invalid step count rejected
        assert!(store
            .upsert_persistent_goal(
                None,
                "非法进度".to_string(),
                Some(4),
                Some(3),
                None,
                None,
                None,
                None,
                None,
            )
            .is_err());

        // Transition to paused -> sets closed_at; restore to active -> clears closed_at
        let paused = store.transition_goal_status(&g1.id, "paused").unwrap();
        assert_eq!(paused.status, "paused");
        assert!(paused.closed_at.is_some());
        assert!(store.list_persistent_goals(Some("active")).unwrap().is_empty());
        assert_eq!(store.list_persistent_goals(Some("paused")).unwrap().len(), 1);

        let restored = store.transition_goal_status(&g1.id, "active").unwrap();
        assert_eq!(restored.status, "active");
        assert_eq!(restored.closed_at, None);

        // Delete records goal tombstone
        store.delete_persistent_goal(&g1.id).unwrap();
        let (snap, _) = store.export_sync_snapshot("Mac").unwrap();
        assert!(snap
            .tombstones
            .iter()
            .any(|t| t.entity_type == "goal" && t.entity_id == g1.id));

        // Cross-day task reschedule recalculates chronological sort_order
        let t_late = store
            .upsert_task(
                None,
                "2026-12-02".to_string(),
                "15:00".to_string(),
                "16:00".to_string(),
                "周三下午".to_string(),
                false,
                None,
            )
            .unwrap();
        let t_move = store
            .upsert_task(
                None,
                "2026-12-01".to_string(),
                "10:00".to_string(),
                "11:00".to_string(),
                "周二改期任务".to_string(),
                false,
                None,
            )
            .unwrap();
        let moved = store
            .move_task_to_date(&t_move.id, "2026-12-02".to_string(), None)
            .unwrap();
        assert_eq!(moved.task_date, "2026-12-02");
        assert_eq!(moved.sort_order, 0);
        let wed = store.get_day("2026-12-02").unwrap();
        assert_eq!(wed.tasks.len(), 2);
        assert_eq!(wed.tasks[0].id, t_move.id);
        assert_eq!(wed.tasks[1].id, t_late.id);
        assert_eq!(wed.tasks[1].sort_order, 1);
        assert!(store.get_day("2026-12-01").unwrap().tasks.is_empty());

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }
}
