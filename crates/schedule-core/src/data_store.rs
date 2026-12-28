mod relocation;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Duration, NaiveDate, NaiveDateTime, Utc};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use uuid::Uuid;

use crate::core_schedule::{
    build_fired_key, compute_free_slots, is_reminder_due_at, parse_time_part,
    validate_goal_status, validate_goal_steps, week_end_of, week_start_of, AppSettings,
    BackupPayload, DailyMemo, DailyTask, DateActivitySummary, DayBundle, DayFreeSlots,
    DueMemoReminder, GoogleAccountProfile, PersistentGoal, ScheduleRangeResult,
    ScheduleRangeSummary, SearchScheduleResult, SyncEntityCounts, SyncSnapshotV1, SyncStateRecord,
    SyncTombstone, SyncedSettings, UnfinishedItemsResult, WeekBundle, WeeklyFocus,
};

const CURRENT_SCHEMA_VERSION: i64 = 5;
const DEFAULT_REMINDER_LEAD_MINUTES: i64 = 10;
const MAX_RANGE_DAYS: i64 = 62;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplySyncedOutcome {
    Applied,
    StaleLocalSeq,
}

pub struct DataStore {
    data_dir: PathBuf,
    conn: Connection,
    observed_data_version: i64,
}

impl DataStore {
    pub fn initialize() -> Result<Self, String> {
        Self::initialize_with_override(None)
    }

    pub fn initialize_with_override(override_dir: Option<&str>) -> Result<Self, String> {
        let data_dir = Self::resolve_data_dir(override_dir)?;
        Self::open_at_dir(data_dir)
    }

    pub fn initialize_readonly_with_override(override_dir: Option<&str>) -> Result<Self, String> {
        let data_dir = Self::resolve_data_dir(override_dir)?;
        Self::open_readonly_at_dir(data_dir)
    }

    pub fn resolve_data_dir(override_dir: Option<&str>) -> Result<PathBuf, String> {
        if let Some(raw) = override_dir {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Ok(expand_tilde(trimmed));
            }
        }
        if let Ok(env_dir) = std::env::var("LOCAL_SCHEDULE_DATA_DIR") {
            let trimmed = env_dir.trim();
            if !trimmed.is_empty() {
                return Ok(expand_tilde(trimmed));
            }
        }
        let default_dir = default_data_dir()?;
        let pointer_file = config_pointer_path()?;
        match fs::read_to_string(&pointer_file) {
            Ok(saved) if !saved.trim().is_empty() => return Ok(PathBuf::from(saved.trim())),
            Ok(_) => return Err("数据目录配置为空，请检查 data_dir.txt".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("读取数据目录配置失败: {e}")),
        }
        Ok(default_dir)
    }

    pub fn open_at_dir(data_dir: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&data_dir).map_err(|e| format_dir_access_error("创建数据目录失败", &data_dir, &e.to_string()))?;
        let exports_dir = data_dir.join("exports");
        fs::create_dir_all(&exports_dir)
            .map_err(|e| format_dir_access_error("创建导出目录失败", &exports_dir, &e.to_string()))?;

        let db_path = data_dir.join("data.sqlite");
        let conn = Connection::open(&db_path)
            .map_err(|e| format_dir_access_error("打开数据库失败", &db_path, &e.to_string()))?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            ",
        )
        .map_err(|e| format_dir_access_error("初始化 SQLite WAL 并发配置失败", &db_path, &e.to_string()))?;

        let mut store = Self {
            data_dir,
            conn,
            observed_data_version: 0,
        };
        store.run_migrations()?;
        let dir_str = store.data_dir.to_string_lossy().to_string();
        if store.read_setting("data_dir").as_deref() != Some(dir_str.as_str()) {
            store.upsert_setting("data_dir", &dir_str)?;
        }
        store.observed_data_version = store.data_version()?;
        Ok(store)
    }

    /// Opens an existing SQLite database strictly in read-only mode without creating directories,
    /// running schema migrations, changing WAL journal mode, or writing to `settings`.
    /// Falls back to SQLite `immutable=1` URI when the parent directory is strictly read-only
    /// and prevents WAL `-shm` file creation.
    pub fn open_readonly_at_dir(data_dir: PathBuf) -> Result<Self, String> {
        let db_path = data_dir.join("data.sqlite");
        if !db_path.exists() {
            return Err(format!(
                "未找到本地日程数据库文件 ({})，请先启动「本地日程」桌面客户端初始化数据，或检查 --data-dir 路径",
                db_path.display()
            ));
        }

        let ro_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let try_normal_ro = || -> Result<Connection, rusqlite::Error> {
            let conn = Connection::open_with_flags(&db_path, ro_flags)?;
            conn.execute_batch(
                "
                PRAGMA query_only = ON;
                PRAGMA busy_timeout = 5000;
                ",
            )?;
            conn.query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?;
            Ok(conn)
        };

        let conn = match try_normal_ro() {
            Ok(c) => c,
            Err(primary_err) => {
                let uri = build_sqlite_readonly_immutable_uri(&db_path);
                let uri_flags = OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX;
                match Connection::open_with_flags(&uri, uri_flags).and_then(|c| {
                    c.execute_batch(
                        "
                        PRAGMA query_only = ON;
                        PRAGMA busy_timeout = 5000;
                        ",
                    )?;
                    c.query_row("SELECT 1 FROM sqlite_master LIMIT 1", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .optional()?;
                    Ok(c)
                }) {
                    Ok(c) => c,
                    Err(_) => {
                        return Err(format_dir_access_error(
                            "以只读模式打开数据库失败",
                            &db_path,
                            &primary_err.to_string(),
                        ));
                    }
                }
            }
        };

        let mut store = Self {
            data_dir,
            conn,
            observed_data_version: 0,
        };
        store.observed_data_version = store.data_version()?;
        Ok(store)
    }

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

    pub fn get_local_change_seq(&self) -> Result<i64, String> {
        self.conn
            .query_row(
                "SELECT local_change_seq FROM sync_state WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("读取 local_change_seq 失败: {}", e))
    }

    fn data_version(&self) -> Result<i64, String> {
        self.conn.query_row("PRAGMA data_version", [], |row| row.get(0))
            .map_err(|e| format!("读取外部变更版本失败: {e}"))
    }

    // Only commits on other connections change this connection-local value.
    pub fn poll_external_change_seq(&mut self) -> Result<Option<i64>, String> {
        let version = self.data_version()?;
        if version == self.observed_data_version {
            return Ok(None);
        }
        let seq = self.get_local_change_seq()?;
        self.observed_data_version = version;
        Ok(Some(seq))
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
        Self::upsert_setting_tx(
            &tx,
            "reminder_lead_minutes",
            &reminder_lead_minutes.to_string(),
        )?;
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
        tx.commit()
            .map_err(|e| format!("提交更新设置事务失败: {}", e))?;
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

    pub fn list_date_activity(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Result<Vec<DateActivitySummary>, String> {
        let start = NaiveDate::parse_from_str(start_date, "%Y-%m-%d")
            .map_err(|_| format!("无效起始日期: {}", start_date))?;
        let end = NaiveDate::parse_from_str(end_date, "%Y-%m-%d")
            .map_err(|_| format!("无效结束日期: {}", end_date))?;
        if end < start {
            return Err("结束日期不能早于起始日期".to_string());
        }
        if (end - start).num_days() > MAX_RANGE_DAYS {
            return Err("单次月度活跃查询区间不能超过 62 天".to_string());
        }

        let mut by_date: BTreeMap<String, DateActivitySummary> = BTreeMap::new();

        let mut task_stmt = self
            .conn
            .prepare(
                "SELECT task_date, COUNT(*), SUM(CASE WHEN is_done != 0 THEN 1 ELSE 0 END)
                 FROM daily_task
                 WHERE task_date >= ?1 AND task_date <= ?2
                 GROUP BY task_date",
            )
            .map_err(|e| format!("查询月度任务统计失败: {}", e))?;

        let task_rows = task_stmt
            .query_map(params![start_date, end_date], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|e| format!("读取月度任务统计失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析月度任务统计失败: {}", e))?;

        for (date, count, done_count) in task_rows {
            by_date.insert(
                date.clone(),
                DateActivitySummary {
                    date,
                    task_count: count.max(0) as usize,
                    done_task_count: done_count.max(0) as usize,
                    memo_count: 0,
                },
            );
        }

        let mut memo_stmt = self
            .conn
            .prepare(
                "SELECT memo_date, COUNT(*)
                 FROM daily_memo
                 WHERE memo_date >= ?1 AND memo_date <= ?2
                 GROUP BY memo_date",
            )
            .map_err(|e| format!("查询月度备忘统计失败: {}", e))?;

        let memo_rows = memo_stmt
            .query_map(params![start_date, end_date], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("读取月度备忘统计失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析月度备忘统计失败: {}", e))?;

        for (date, count) in memo_rows {
            let entry = by_date
                .entry(date.clone())
                .or_insert_with(|| DateActivitySummary {
                    date,
                    task_count: 0,
                    done_task_count: 0,
                    memo_count: 0,
                });
            entry.memo_count = count.max(0) as usize;
        }

        Ok(by_date.into_values().collect())
    }

    pub fn get_focus_by_id(&self, id: &str) -> Result<Option<WeeklyFocus>, String> {
        self.conn
            .query_row(
                "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                 FROM weekly_focus WHERE id = ?1",
                params![id],
                map_focus_row,
            )
            .optional()
            .map_err(|e| format!("查询周重点失败: {}", e))
    }

    pub fn get_task_by_id(&self, id: &str) -> Result<Option<DailyTask>, String> {
        self.conn
            .query_row(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task WHERE id = ?1",
                params![id],
                map_task_row,
            )
            .optional()
            .map_err(|e| format!("查询待办失败: {}", e))
    }

    pub fn get_memo_by_id(&self, id: &str) -> Result<Option<DailyMemo>, String> {
        self.conn
            .query_row(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo WHERE id = ?1",
                params![id],
                map_memo_row,
            )
            .optional()
            .map_err(|e| format!("查询日备忘失败: {}", e))
    }

    pub fn get_persistent_goal_by_id(&self, id: &str) -> Result<Option<PersistentGoal>, String> {
        self.conn
            .query_row(
                "SELECT id, title, current_step, total_steps, target_text, note, status, sort_order, started_at, closed_at, created_at, updated_at
                 FROM persistent_goal WHERE id = ?1",
                params![id],
                map_goal_row,
            )
            .optional()
            .map_err(|e| format!("查询跨周目标失败: {}", e))
    }

    pub fn entity_exists(&self, entity_type: &str, id: &str) -> Result<bool, String> {
        let table = match entity_type {
            "focus" => "weekly_focus",
            "task" => "daily_task",
            "memo" => "daily_memo",
            "goal" => "persistent_goal",
            _ => return Err(format!("不支持的实体类型: {}", entity_type)),
        };
        let exists: Option<i64> = self
            .conn
            .query_row(
                &format!("SELECT 1 FROM {} WHERE id = ?1 LIMIT 1", table),
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("校验 {} 记录是否存在失败: {}", entity_type, e))?;
        Ok(exists.is_some())
    }

    pub fn toggle_item_done(
        &mut self,
        entity_type: &str,
        id: &str,
        is_done: bool,
    ) -> Result<serde_json::Value, String> {
        let now = Utc::now().to_rfc3339();
        let done_int: i64 = if is_done { 1 } else { 0 };
        match entity_type {
            "focus" => {
                if !self.entity_exists("focus", id)? {
                    return Err(format!("未找到周重点: {}", id));
                }
                let tx = self
                    .conn
                    .transaction()
                    .map_err(|e| format!("开启更新周重点状态事务失败: {}", e))?;
                tx.execute(
                    "UPDATE weekly_focus SET is_done = ?1, updated_at = ?2 WHERE id = ?3",
                    params![done_int, &now, id],
                )
                .map_err(|e| format!("更新周重点状态失败: {}", e))?;
                Self::bump_local_change_seq_tx(&tx)?;
                tx.commit()
                    .map_err(|e| format!("提交更新周重点状态事务失败: {}", e))?;

                let item: WeeklyFocus = self
                    .conn
                    .query_row(
                        "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                         FROM weekly_focus WHERE id = ?1",
                        params![id],
                        map_focus_row,
                    )
                    .map_err(|e| format!("读取更新后的周重点失败: {}", e))?;
                serde_json::to_value(item).map_err(|e| format!("序列化周重点失败: {}", e))
            }
            "task" => {
                if !self.entity_exists("task", id)? {
                    return Err(format!("未找到日待办: {}", id));
                }
                let tx = self
                    .conn
                    .transaction()
                    .map_err(|e| format!("开启更新日待办状态事务失败: {}", e))?;
                tx.execute(
                    "UPDATE daily_task SET is_done = ?1, updated_at = ?2 WHERE id = ?3",
                    params![done_int, &now, id],
                )
                .map_err(|e| format!("更新日待办状态失败: {}", e))?;
                Self::bump_local_change_seq_tx(&tx)?;
                tx.commit()
                    .map_err(|e| format!("提交更新日待办状态事务失败: {}", e))?;

                let item = self
                    .get_task_by_id(id)?
                    .ok_or_else(|| format!("未找到日待办: {}", id))?;
                serde_json::to_value(item).map_err(|e| format!("序列化日待办失败: {}", e))
            }
            _ => Err(format!(
                "toggle_item_done 仅支持 focus 或 task，收到: {}",
                entity_type
            )),
        }
    }

    pub fn query_schedule_range(
        &self,
        start_date: &str,
        end_date: &str,
        include_active_goals: bool,
    ) -> Result<ScheduleRangeResult, String> {
        let start = NaiveDate::parse_from_str(start_date, "%Y-%m-%d")
            .map_err(|_| format!("无效起始日期「{}」，应为 YYYY-MM-DD", start_date))?;
        let end = NaiveDate::parse_from_str(end_date, "%Y-%m-%d")
            .map_err(|_| format!("无效结束日期「{}」，应为 YYYY-MM-DD", end_date))?;
        if end < start {
            return Err("结束日期不能早于起始日期".to_string());
        }
        let span_days = (end - start).num_days() + 1;
        if span_days > MAX_RANGE_DAYS {
            return Err(format!(
                "查询区间跨度不能超过 {} 天（当前 {} 天）",
                MAX_RANGE_DAYS, span_days
            ));
        }

        let start_week = week_start_of(start_date)?;
        let end_week = week_start_of(end_date)?;

        let mut focus_stmt = self
            .conn
            .prepare(
                "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                 FROM weekly_focus
                 WHERE week_start >= ?1 AND week_start <= ?2
                 ORDER BY week_start ASC, sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询区间周重点失败: {}", e))?;
        let weekly_focus = focus_stmt
            .query_map(params![&start_week, &end_week], map_focus_row)
            .map_err(|e| format!("读取区间周重点失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析区间周重点失败: {}", e))?;

        let mut task_stmt = self
            .conn
            .prepare(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task
                 WHERE task_date >= ?1 AND task_date <= ?2
                 ORDER BY task_date ASC, sort_order ASC, start_time ASC, end_time ASC, created_at ASC",
            )
            .map_err(|e| format!("查询区间日待办失败: {}", e))?;
        let daily_tasks = task_stmt
            .query_map(params![start_date, end_date], map_task_row)
            .map_err(|e| format!("读取区间日待办失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析区间日待办失败: {}", e))?;

        let mut memo_stmt = self
            .conn
            .prepare(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo
                 WHERE memo_date >= ?1 AND memo_date <= ?2
                 ORDER BY memo_date ASC, sort_order ASC, created_at ASC",
            )
            .map_err(|e| format!("查询区间日备忘失败: {}", e))?;
        let daily_memos = memo_stmt
            .query_map(params![start_date, end_date], map_memo_row)
            .map_err(|e| format!("读取区间日备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析区间日备忘失败: {}", e))?;

        let active_goals = if include_active_goals {
            Some(self.list_persistent_goals(Some("active"))?)
        } else {
            None
        };

        let mut tasks_by_date: BTreeMap<String, Vec<DailyTask>> = BTreeMap::new();
        for task in &daily_tasks {
            tasks_by_date
                .entry(task.task_date.clone())
                .or_default()
                .push(task.clone());
        }

        let mut free_slots_by_date = Vec::with_capacity(span_days as usize);
        let mut cursor = start;
        while cursor <= end {
            let ds = cursor.format("%Y-%m-%d").to_string();
            let day_tasks = tasks_by_date.get(&ds).map(|v| v.as_slice()).unwrap_or(&[]);
            let free_slots = compute_free_slots(day_tasks, "08:00", "22:00")?;
            free_slots_by_date.push(DayFreeSlots {
                date: ds,
                free_slots,
            });
            cursor += Duration::days(1);
        }

        let summary = ScheduleRangeSummary {
            focus_total: weekly_focus.len(),
            focus_done: weekly_focus.iter().filter(|f| f.is_done).count(),
            task_total: daily_tasks.len(),
            task_done: daily_tasks.iter().filter(|t| t.is_done).count(),
            memo_total: daily_memos.len(),
            active_goal_total: active_goals.as_ref().map(|g| g.len()).unwrap_or(0),
        };

        Ok(ScheduleRangeResult {
            start_date: start_date.to_string(),
            end_date: end_date.to_string(),
            weekly_focus,
            daily_tasks,
            daily_memos,
            active_goals,
            free_slots_by_date,
            summary,
        })
    }

    pub fn search_schedule(
        &self,
        query: &str,
        start_date: Option<&str>,
        end_date: Option<&str>,
        include_goals: bool,
        limit: usize,
    ) -> Result<SearchScheduleResult, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err("搜索关键词不能为空".to_string());
        }
        if let Some(s) = start_date {
            NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .map_err(|_| format!("无效起始日期「{}」，应为 YYYY-MM-DD", s))?;
        }
        if let Some(e) = end_date {
            NaiveDate::parse_from_str(e, "%Y-%m-%d")
                .map_err(|_| format!("无效结束日期「{}」，应为 YYYY-MM-DD", e))?;
        }
        let capped_limit = limit.clamp(1, 100);
        let needle = trimmed.to_lowercase();

        let start_week = match start_date {
            Some(s) => Some(week_start_of(s)?),
            None => None,
        };
        let end_week = match end_date {
            Some(e) => Some(week_start_of(e)?),
            None => None,
        };

        let mut focus_stmt = self
            .conn
            .prepare(
                "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                 FROM weekly_focus
                 ORDER BY week_start DESC, sort_order ASC",
            )
            .map_err(|e| format!("检索周重点失败: {}", e))?;
        let mut weekly_focus: Vec<WeeklyFocus> = focus_stmt
            .query_map([], map_focus_row)
            .map_err(|e| format!("读取周重点失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析周重点失败: {}", e))?
            .into_iter()
            .filter(|f| {
                if let Some(ref sw) = start_week {
                    if f.week_start < *sw {
                        return false;
                    }
                }
                if let Some(ref ew) = end_week {
                    if f.week_start > *ew {
                        return false;
                    }
                }
                f.title.to_lowercase().contains(&needle)
                    || f.target_text
                        .as_deref()
                        .map(|t| t.to_lowercase().contains(&needle))
                        .unwrap_or(false)
                    || f.status_note
                        .as_deref()
                        .map(|t| t.to_lowercase().contains(&needle))
                        .unwrap_or(false)
            })
            .collect();

        let mut task_stmt = self
            .conn
            .prepare(
                "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                 FROM daily_task
                 ORDER BY task_date DESC, start_time ASC",
            )
            .map_err(|e| format!("检索日待办失败: {}", e))?;
        let mut daily_tasks: Vec<DailyTask> = task_stmt
            .query_map([], map_task_row)
            .map_err(|e| format!("读取日待办失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日待办失败: {}", e))?
            .into_iter()
            .filter(|t| {
                if let Some(s) = start_date {
                    if t.task_date.as_str() < s {
                        return false;
                    }
                }
                if let Some(e) = end_date {
                    if t.task_date.as_str() > e {
                        return false;
                    }
                }
                t.title.to_lowercase().contains(&needle)
            })
            .collect();

        let mut memo_stmt = self
            .conn
            .prepare(
                "SELECT id, memo_date, content, reminder_time, sort_order, created_at, updated_at
                 FROM daily_memo
                 ORDER BY memo_date DESC, sort_order ASC",
            )
            .map_err(|e| format!("检索日备忘失败: {}", e))?;
        let mut daily_memos: Vec<DailyMemo> = memo_stmt
            .query_map([], map_memo_row)
            .map_err(|e| format!("读取日备忘失败: {}", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("解析日备忘失败: {}", e))?
            .into_iter()
            .filter(|m| {
                if let Some(s) = start_date {
                    if m.memo_date.as_str() < s {
                        return false;
                    }
                }
                if let Some(e) = end_date {
                    if m.memo_date.as_str() > e {
                        return false;
                    }
                }
                m.content.to_lowercase().contains(&needle)
            })
            .collect();

        let mut persistent_goals = if include_goals {
            self.list_persistent_goals(None)?
                .into_iter()
                .filter(|g| {
                    g.title.to_lowercase().contains(&needle)
                        || g.note.to_lowercase().contains(&needle)
                        || g.target_text
                            .as_deref()
                            .map(|t| t.to_lowercase().contains(&needle))
                            .unwrap_or(false)
                })
                .collect()
        } else {
            Vec::new()
        };

        // Round-robin quota allocation across buckets so no single entity type starves others.
        let lengths = [
            daily_tasks.len(),
            daily_memos.len(),
            weekly_focus.len(),
            persistent_goals.len(),
        ];
        let mut quotas = [0usize; 4];
        let mut remaining = capped_limit;
        while remaining > 0 {
            let mut progressed = false;
            for i in 0..4 {
                if quotas[i] < lengths[i] && remaining > 0 {
                    quotas[i] += 1;
                    remaining -= 1;
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        daily_tasks.truncate(quotas[0]);
        daily_memos.truncate(quotas[1]);
        weekly_focus.truncate(quotas[2]);
        persistent_goals.truncate(quotas[3]);

        let total_matches =
            weekly_focus.len() + daily_tasks.len() + daily_memos.len() + persistent_goals.len();

        Ok(SearchScheduleResult {
            query: trimmed.to_string(),
            weekly_focus,
            daily_tasks,
            daily_memos,
            persistent_goals,
            total_matches,
        })
    }

    pub fn query_unfinished_items(
        &self,
        before_date: &str,
        days_back: i64,
        include_focus: bool,
        include_tasks: bool,
        include_goals: bool,
    ) -> Result<UnfinishedItemsResult, String> {
        let before = NaiveDate::parse_from_str(before_date, "%Y-%m-%d")
            .map_err(|_| format!("无效截止日期「{}」，应为 YYYY-MM-DD", before_date))?;
        let clamped_days = days_back.clamp(1, 180);
        let start = before - Duration::days(clamped_days);
        let start_str = start.format("%Y-%m-%d").to_string();

        let weekly_focus = if include_focus {
            let start_week = week_start_of(&start_str)?;
            let before_week = week_start_of(before_date)?;
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, week_start, title, target_text, status_note, is_done, sort_order, created_at, updated_at
                     FROM weekly_focus
                     WHERE is_done = 0 AND week_start >= ?1 AND week_start <= ?2
                     ORDER BY week_start ASC, sort_order ASC",
                )
                .map_err(|e| format!("查询未完成周重点失败: {}", e))?;
            let rows = stmt
                .query_map(params![&start_week, &before_week], map_focus_row)
                .map_err(|e| format!("读取未完成周重点失败: {}", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析未完成周重点失败: {}", e))?;
            rows
        } else {
            Vec::new()
        };

        let daily_tasks = if include_tasks {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, task_date, start_time, end_time, title, is_done, sort_order, created_at, updated_at
                     FROM daily_task
                     WHERE is_done = 0 AND task_date >= ?1 AND task_date <= ?2
                     ORDER BY task_date ASC, sort_order ASC, start_time ASC",
                )
                .map_err(|e| format!("查询未完成日待办失败: {}", e))?;
            let rows = stmt
                .query_map(params![&start_str, before_date], map_task_row)
                .map_err(|e| format!("读取未完成日待办失败: {}", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("解析未完成日待办失败: {}", e))?;
            rows
        } else {
            Vec::new()
        };

        let persistent_goals = if include_goals {
            self.list_persistent_goals(None)?
                .into_iter()
                .filter(|g| g.status == "active" || g.status == "paused")
                .collect()
        } else {
            Vec::new()
        };

        Ok(UnfinishedItemsResult {
            before_date: before_date.to_string(),
            start_date: start_str,
            weekly_focus,
            daily_tasks,
            persistent_goals,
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

    pub(crate) fn begin_task_write(&self) -> Result<rusqlite::Transaction<'_>, String> {
        rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("锁定待办写事务失败: {e}"))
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
        let tx = self.begin_task_write()?;
        let task = Self::upsert_task_tx(&tx, id, task_date, start_time_raw, end_time_raw, title, is_done, sort_order)?;
        tx.commit().map_err(|e| format!("提交待办事务失败: {e}"))?;
        Ok(task)
    }

    pub(crate) fn upsert_task_tx(
        tx: &rusqlite::Transaction<'_>,
        id: Option<String>,
        task_date: String,
        start_time_raw: String,
        end_time_raw: String,
        title: String,
        is_done: bool,
        sort_order: Option<i64>,
    ) -> Result<DailyTask, String> {
        NaiveDate::parse_from_str(&task_date, "%Y-%m-%d")
            .map_err(|_| format!("无效日期格式「{}」，应为 YYYY-MM-DD", task_date))?;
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
        let existing: Option<(String, i64)> = tx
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
                let mut stmt = tx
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

        Self::clear_tombstone_tx(tx, "task", &item_id)?;
        Self::bump_local_change_seq_tx(tx)?;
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
        NaiveDate::parse_from_str(&memo_date, "%Y-%m-%d")
            .map_err(|_| format!("无效日期格式「{}」，应为 YYYY-MM-DD", memo_date))?;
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
        let tx = self.begin_task_write()?;
        let task = Self::move_task_to_date_tx(&tx, id, target_date, target_sort_order)?;
        tx.commit().map_err(|e| format!("提交待办事务失败: {e}"))?;
        Ok(task)
    }

    pub(crate) fn move_task_to_date_tx(
        tx: &rusqlite::Transaction<'_>,
        id: &str,
        target_date: String,
        target_sort_order: Option<i64>,
    ) -> Result<DailyTask, String> {
        NaiveDate::parse_from_str(&target_date, "%Y-%m-%d")
            .map_err(|_| format!("无效目标日期格式「{}」，应为 YYYY-MM-DD", target_date))?;

        let existing: DailyTask = tx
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
                    let mut stmt = tx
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

        Self::bump_local_change_seq_tx(tx)?;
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
        let tomorrow = (now_local.date() + Duration::days(1))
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

    pub fn set_account_bound(
        &mut self,
        profile: &GoogleAccountProfile,
    ) -> Result<SyncStateRecord, String> {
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
        self.snapshot_with_hook(device_name, || {})
    }

    // Keep every SELECT on the same WAL snapshot, including the change cursor.
    fn snapshot_with_hook(
        &self,
        device_name: &str,
        after_rows: impl FnOnce(),
    ) -> Result<(SyncSnapshotV1, i64), String> {
        let _read = self.conn.unchecked_transaction()
            .map_err(|e| format!("启动快照读事务失败: {e}"))?;
        let backup = self.export_all()?;
        after_rows();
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
            .query_row(
                "SELECT local_change_seq FROM sync_state WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("读取本地变更序号失败: {}", e))?;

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

fn format_dir_access_error(prefix: &str, path: &Path, err_msg: &str) -> String {
    let lower = err_msg.to_lowercase();
    let is_perm = lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("os error 1")
        || lower.contains("unable to open database file");
    if is_perm {
        format!(
            "{} ({}): {}。若在 macOS 下通过外部 Agent 客户端访问「文稿」目录，请在「系统设置 → 隐私与安全性 → 文件与文件夹」中为对应客户端开启「文稿文件夹」权限，或在本地日程设置中将数据目录迁出文稿文件夹。",
            prefix,
            path.display(),
            err_msg
        )
    } else {
        format!("{} ({}): {}", prefix, path.display(), err_msg)
    }
}

fn build_sqlite_readonly_immutable_uri(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(normalized.len() + 16);
    for ch in normalized.chars() {
        match ch {
            '%' => escaped.push_str("%25"),
            '?' => escaped.push_str("%3F"),
            '#' => escaped.push_str("%23"),
            _ => escaped.push(ch),
        }
    }
    if escaped.starts_with('/') {
        format!("file://{}?mode=ro&immutable=1", escaped)
    } else {
        format!("file:///{}?mode=ro&immutable=1", escaped)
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
    fn snapshot_cursor_matches_rows_during_external_commit() {
        let (desktop, dir) = temp_store("snapshot");
        let mut agent = DataStore::open_at_dir(dir.clone()).unwrap();
        let before = desktop.get_local_change_seq().unwrap();
        let (first, seq) = desktop.snapshot_with_hook("desktop", || {
            agent.upsert_memo(None, "2026-12-18".into(), "external".into(), None, None).unwrap();
        }).unwrap();
        assert!(first.daily_memo.is_empty());
        assert_eq!(seq, before);
        let (next, next_seq) = desktop.export_sync_snapshot("desktop").unwrap();
        assert_eq!(next_seq, before + 1);
        assert_eq!(next.daily_memo[0].content, "external");
        drop((agent, desktop));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn local_commit_does_not_mask_external_change_before_poll() {
        let (mut desktop, dir) = temp_store("interleaved");
        let mut agent = DataStore::open_at_dir(dir.clone()).unwrap();
        agent.upsert_memo(None, "2026-12-18".into(), "external".into(), None, None).unwrap();
        desktop.upsert_memo(None, "2026-12-19".into(), "local".into(), None, None).unwrap();
        assert_eq!(desktop.poll_external_change_seq().unwrap(), Some(2));
        assert_eq!(desktop.poll_external_change_seq().unwrap(), None);
        drop((agent, desktop));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_wal_dual_connection_and_external_seq_detection() {
        let (mut desktop, dir) = temp_store("wal_dual");

        // In-process writes do not change data_version -> poll_external_change_seq returns None
        desktop
            .upsert_task(
                None,
                "2026-12-16".to_string(),
                "09:00".to_string(),
                "10:00".to_string(),
                "桌面写入".to_string(),
                false,
                None,
            )
            .unwrap();
        assert_eq!(desktop.poll_external_change_seq().unwrap(), None);

        // External connection (simulating local-schedule-mcp) writes concurrently in WAL mode
        {
            let mut mcp_conn = DataStore::open_at_dir(dir.clone()).unwrap();
            mcp_conn
                .upsert_memo(
                    None,
                    "2026-12-16".to_string(),
                    "外部 MCP 备忘".to_string(),
                    Some("15:00".to_string()),
                    None,
                )
                .unwrap();
        }

        // Desktop observer detects external seq increment exactly once
        let ext_seq = desktop.poll_external_change_seq().unwrap();
        assert!(ext_seq.is_some());
        assert_eq!(desktop.poll_external_change_seq().unwrap(), None);

        let day = desktop.get_day("2026-12-16").unwrap();
        assert_eq!(day.tasks.len(), 1);
        assert_eq!(day.memos.len(), 1);

        drop(desktop);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_query_range_search_unfinished_and_toggle_done() {
        let (mut store, dir) = temp_store("mcp_queries");

        let f = store
            .upsert_focus(
                None,
                "2026-12-16".to_string(),
                "发布 0.8.0 MCP".to_string(),
                Some("周五前".to_string()),
                None,
                false,
                None,
            )
            .unwrap();
        let t = store
            .upsert_task(
                None,
                "2026-12-16".to_string(),
                "10:00".to_string(),
                "11:30".to_string(),
                "MCP 联调评审".to_string(),
                false,
                None,
            )
            .unwrap();
        store
            .upsert_memo(
                None,
                "2026-12-16".to_string(),
                "记得测试 Windows 路径转义".to_string(),
                Some("16:00".to_string()),
                None,
            )
            .unwrap();
        store
            .upsert_persistent_goal(
                None,
                "构建 Agent 工具生态".to_string(),
                Some(1),
                Some(3),
                None,
                Some("MCP 优先".to_string()),
                None,
                None,
                None,
            )
            .unwrap();

        let range = store
            .query_schedule_range("2026-12-16", "2026-12-17", true)
            .unwrap();
        assert_eq!(range.summary.focus_total, 1);
        assert_eq!(range.summary.task_total, 1);
        assert_eq!(range.summary.memo_total, 1);
        assert_eq!(range.summary.active_goal_total, 1);
        assert_eq!(range.free_slots_by_date.len(), 2);
        assert_eq!(range.free_slots_by_date[0].free_slots.len(), 2);
        assert_eq!(range.free_slots_by_date[0].free_slots[0].start_time, "08:00");
        assert_eq!(range.free_slots_by_date[0].free_slots[0].end_time, "10:00");

        let search = store
            .search_schedule("mcp", None, None, true, 30)
            .unwrap();
        assert_eq!(search.weekly_focus.len(), 1);
        assert_eq!(search.daily_tasks.len(), 1);
        assert_eq!(search.persistent_goals.len(), 1);

        let unfinished = store
            .query_unfinished_items("2026-12-16", 30, true, true, true)
            .unwrap();
        assert_eq!(unfinished.weekly_focus.len(), 1);
        assert_eq!(unfinished.daily_tasks.len(), 1);
        assert_eq!(unfinished.persistent_goals.len(), 1);

        store.toggle_item_done("task", &t.id, true).unwrap();
        store.toggle_item_done("focus", &f.id, true).unwrap();
        assert!(store.toggle_item_done("task", "non-existent", true).is_err());

        let unfinished_after = store
            .query_unfinished_items("2026-12-16", 30, true, true, true)
            .unwrap();
        assert!(unfinished_after.weekly_focus.is_empty());
        assert!(unfinished_after.daily_tasks.is_empty());
        assert_eq!(unfinished_after.persistent_goals.len(), 1);

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_relocation_copies_wal_and_commits_pointer() {
        let (mut store, dir1) = temp_store("wal_move_src");
        let dir2 = std::env::temp_dir().join(format!(
            "local_schedule_test_wal_move_dst_{}",
            Uuid::new_v4()
        ));

        store
            .upsert_task(
                None,
                "2026-12-16".to_string(),
                "14:00".to_string(),
                "15:00".to_string(),
                "WAL 搬迁测试任务".to_string(),
                false,
                None,
            )
            .unwrap();

        let pointer = dir1.join("test-pointer.txt");
        fs::write(&pointer, dir1.to_str().unwrap()).unwrap();
        let cfg = store.relocate(&dir2, &pointer).unwrap();
        assert_eq!(fs::read_to_string(pointer).unwrap(), dir2.to_string_lossy());
        assert!(dir1.join("data.sqlite").is_file());
        assert_eq!(PathBuf::from(&cfg.data_dir), dir2);
        let day = store.get_day("2026-12-16").unwrap();
        assert_eq!(day.tasks.len(), 1);
        assert_eq!(day.tasks[0].title, "WAL 搬迁测试任务");

        drop(store);
        let _ = fs::remove_dir_all(dir1);
        let _ = fs::remove_dir_all(dir2);
    }

    #[cfg(unix)]
    #[test]
    fn test_readonly_open_works_on_readonly_db_and_readonly_dir() {
        use std::os::unix::fs::PermissionsExt;

        let (mut store, dir) = temp_store("readonly_db");
        store
            .upsert_task(
                None,
                "2026-12-16".to_string(),
                "09:30".to_string(),
                "10:30".to_string(),
                "只读测试待办".to_string(),
                false,
                None,
            )
            .unwrap();
        store
            .upsert_persistent_goal(
                None,
                "只读测试目标".to_string(),
                Some(1),
                Some(2),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        drop(store);

        // Remove exports dir and lock down permissions on db file and directory
        let _ = fs::remove_dir_all(dir.join("exports"));
        let db_path = dir.join("data.sqlite");
        fs::set_permissions(&db_path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();

        let ro_store = DataStore::open_readonly_at_dir(dir.clone()).unwrap();
        let range = ro_store
            .query_schedule_range("2026-12-16", "2026-12-16", true)
            .unwrap();
        assert_eq!(range.daily_tasks.len(), 1);
        assert_eq!(range.daily_tasks[0].title, "只读测试待办");
        assert_eq!(range.active_goals.as_ref().unwrap().len(), 1);

        let search = ro_store.search_schedule("只读", None, None, true, 10).unwrap();
        assert_eq!(search.daily_tasks.len(), 1);
        assert_eq!(search.persistent_goals.len(), 1);
        drop(ro_store);

        // Restore permissions before cleanup
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o755));
        let _ = fs::set_permissions(&db_path, fs::Permissions::from_mode(0o644));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_list_date_activity_aggregates_tasks_and_memos_within_range() {
        let (mut store, dir) = temp_store("date_activity");
        store
            .upsert_task(
                None,
                "2026-12-21".to_string(),
                "09:00".to_string(),
                "10:00".to_string(),
                "任务一".to_string(),
                true,
                None,
            )
            .unwrap();
        store
            .upsert_task(
                None,
                "2026-12-21".to_string(),
                "11:00".to_string(),
                "12:00".to_string(),
                "任务二".to_string(),
                false,
                None,
            )
            .unwrap();
        store
            .upsert_memo(
                None,
                "2026-12-21".to_string(),
                "备忘一".to_string(),
                None,
                None,
            )
            .unwrap();
        store
            .upsert_memo(
                None,
                "2026-12-25".to_string(),
                "圣诞备忘".to_string(),
                Some("18:00".to_string()),
                None,
            )
            .unwrap();
        store
            .upsert_memo(
                None,
                "2027-01-15".to_string(),
                "下月备忘".to_string(),
                None,
                None,
            )
            .unwrap();

        let summary = store
            .list_date_activity("2026-11-30", "2027-01-10")
            .unwrap();
        assert_eq!(summary.len(), 2);
        assert_eq!(
            summary[0],
            DateActivitySummary {
                date: "2026-12-21".to_string(),
                task_count: 2,
                done_task_count: 1,
                memo_count: 1,
            }
        );
        assert_eq!(
            summary[1],
            DateActivitySummary {
                date: "2026-12-25".to_string(),
                task_count: 0,
                done_task_count: 0,
                memo_count: 1,
            }
        );

        assert!(store.list_date_activity("2026-12-31", "2026-12-01").is_err());
        assert!(store.list_date_activity("2026-01-01", "2026-06-01").is_err());

        drop(store);
        let _ = fs::remove_dir_all(dir);
    }
}
