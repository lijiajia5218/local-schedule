use super::*;
use std::fs::File;
use std::io::{self, Write};

fn lock_directory(dir: &Path, exclusive: bool) -> Result<File, String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    let file = File::options().read(true).write(true).create(true).truncate(false)
        .open(dir.join(".relocation.lock")).map_err(|e| format!("打开目录锁失败: {e}"))?;
    if exclusive { file.try_lock() } else { file.try_lock_shared() }
        .map_err(|e| format!("数据目录正在使用或搬迁，请稍后重试: {e}"))?;
    Ok(file)
}

// Track only files created by this attempt. Leave pre-existing files untouched.
#[derive(Default)]
struct PendingFiles(Vec<PathBuf>);

impl PendingFiles {
    fn create(&mut self, path: PathBuf) -> io::Result<File> {
        let file = File::create_new(&path)?;
        self.0.push(path);
        Ok(file)
    }

    fn copy_folder(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if !from.try_exists()? { return Ok(()); }
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() { continue; }
            let mut src = File::open(entry.path())?;
            let mut dst = self.create(to.join(entry.file_name()))?;
            io::copy(&mut src, &mut dst)?;
            dst.sync_all()?;
        }
        Ok(())
    }
}

impl Drop for PendingFiles {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_file(path);
        }
    }
}

impl DataStore {
    pub(crate) fn open_mcp_writer(override_dir: Option<&str>) -> Result<(Self, File), String> {
        let dir = Self::resolve_data_dir(override_dir)?;
        let guard = lock_directory(&dir, false)?;
        // A migration may have finished between resolving the pointer and locking.
        if Self::resolve_data_dir(override_dir)? != dir {
            return Err("数据目录已变更，请重试".into());
        }
        Ok((Self::open_at_dir(dir)?, guard))
    }

    pub fn update_data_dir(&mut self, new_dir_raw: &str) -> Result<AppSettings, String> {
        if new_dir_raw.trim().is_empty() { return Err("数据目录路径不能为空".into()); }
        if std::env::var("LOCAL_SCHEDULE_DATA_DIR").is_ok_and(|v| !v.trim().is_empty()) {
            return Err("请先取消 LOCAL_SCHEDULE_DATA_DIR 环境变量再搬迁数据目录".into());
        }
        self.relocate(&expand_tilde(new_dir_raw.trim()), &config_pointer_path()?)
    }

    pub(super) fn relocate(&mut self, target: &Path, pointer: &Path) -> Result<AppSettings, String> {
        if target == self.data_dir { return self.get_settings(); }
        if !target.is_absolute() { return Err("请指定绝对路径".into()); }
        let _source_lock = lock_directory(&self.data_dir, true)?;
        let _target_lock = lock_directory(target, true)?;
        let db = target.join("data.sqlite");
        for name in ["data.sqlite", "data.sqlite-wal", "data.sqlite-shm", "data.sqlite-journal"] {
            match fs::symlink_metadata(target.join(name)) {
                Ok(_) => return Err(format!("目标目录已有 {name}，请选择空目录")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("检查目标目录失败: {e}")),
            }
        }

        // Freeze SQLite writers too. The backup reader must use a separate connection
        // because SQLite cannot back up from a connection holding a write transaction.
        let _freeze = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("锁定源数据库失败: {e}"))?;
        let reader = Connection::open_with_flags(self.data_dir.join("data.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("读取源数据库失败: {e}"))?;
        let mut pending = PendingFiles::default();
        pending.create(db.clone()).map_err(|e| format!("创建目标数据库失败: {e}"))?;
        reader.backup(rusqlite::DatabaseName::Main, &db, None)
            .map_err(|e| format!("复制数据库失败: {e}"))?;
        let next = Self::open_at_dir(target.to_owned())?;
        let check: String = next.conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| format!("验证目标数据库失败: {e}"))?;
        if check != "ok" { return Err(format!("目标数据库完整性检查失败: {check}")); }
        let settings = next.get_settings()?;
        for name in ["exports", "backups"] {
            pending.copy_folder(&self.data_dir.join(name), &target.join(name))
                .map_err(|e| format!("复制 {name} 失败，请检查权限及同名文件: {e}"))?;
        }

        let parent = pointer.parent().ok_or("数据目录配置路径无效")?;
        fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        let tmp = parent.join(format!(".data_dir-{}.tmp", Uuid::new_v4()));
        let mut file = pending.create(tmp.clone()).map_err(|e| format!("创建临时配置失败: {e}"))?;
        file.write_all(settings.data_dir.as_bytes()).and_then(|_| file.sync_all())
            .map_err(|e| format!("保存目录配置失败: {e}"))?;
        drop(file);
        fs::rename(tmp, pointer).map_err(|e| format!("切换目录配置失败: {e}"))?;
        // No fallible steps after publication. Preserve the old DB for recovery.
        pending.0.clear();
        drop(_freeze);
        *self = next;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (DataStore, PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("relocation-{}", Uuid::new_v4()));
        let src = root.join("src");
        let mut store = DataStore::open_at_dir(src.clone()).unwrap();
        store.upsert_memo(None, "2026-12-18".into(), "source".into(), None, None).unwrap();
        let pointer = root.join("pointer");
        fs::write(&pointer, src.to_str().unwrap()).unwrap();
        (store, root.join("dest"), pointer, root)
    }

    #[test]
    fn json_restore_then_relocate_and_reopen_preserves_rows_and_cursor() {
        let (mut store, dst, pointer, root) = fixture();
        let date = "2026-12-18".to_string();
        store.upsert_focus(None, date.clone(), "focus".into(), None, None, false, None).unwrap();
        store.upsert_task(None, date, "09:00".into(), "10:00".into(), "task".into(), false, None).unwrap();
        store.upsert_persistent_goal(
            None, "goal".into(), Some(1), Some(3), None, None, None, None, None,
        ).unwrap();
        let original = store.export_all().unwrap();
        let json = serde_json::to_vec(&original).unwrap();
        store.delete_memo(&original.daily_memo[0].id).unwrap();
        let seq = store.get_local_change_seq().unwrap();

        // A duplicate key fails after the DELETEs. No partial restore may survive.
        let mut invalid = original.clone();
        invalid.daily_memo.push(original.daily_memo[0].clone());
        assert!(store.restore_all(invalid).is_err());
        assert!(store.export_all().unwrap().daily_memo.is_empty());
        assert_eq!(store.get_local_change_seq().unwrap(), seq);

        store.restore_all(serde_json::from_slice(&json).unwrap()).unwrap();
        store.relocate(&dst, &pointer).unwrap();
        drop(store);
        let reopened = DataStore::open_at_dir(PathBuf::from(fs::read_to_string(pointer).unwrap())).unwrap();
        let (snap, cursor) = reopened.export_sync_snapshot("test").unwrap();
        assert_eq!(cursor, seq + 1);
        assert_eq!(snap.weekly_focus, original.weekly_focus);
        assert_eq!(snap.daily_task, original.daily_task);
        assert_eq!(snap.daily_memo, original.daily_memo);
        assert_eq!(snap.persistent_goals, original.persistent_goals);
        assert!(snap.tombstones.is_empty());
        drop(reopened);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn existing_destination_is_never_replaced_or_selected() {
        let (mut store, dst, pointer, root) = fixture();
        fs::create_dir(&dst).unwrap();
        for name in ["data.sqlite", "data.sqlite-wal", "data.sqlite-shm", "data.sqlite-journal"] {
            let existing = dst.join(name);
            fs::write(&existing, b"keep").unwrap();
            assert!(store.relocate(&dst, &pointer).is_err());
            assert_eq!(fs::read(&existing).unwrap(), b"keep");
            fs::remove_file(existing).unwrap();
        }
        assert_eq!(store.data_dir(), root.join("src"));
        assert_eq!(fs::read_to_string(pointer).unwrap(), store.data_dir().to_string_lossy());
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn pointer_failure_rolls_back_copy_and_keeps_live_connection() {
        let (mut store, dst, pointer, root) = fixture();
        fs::write(store.exports_dir().join("week.md"), b"week").unwrap();
        fs::create_dir_all(store.backups_dir()).unwrap();
        fs::write(store.backups_dir().join("old.json"), b"backup").unwrap();
        let invalid = root.join("directory-not-file");
        fs::create_dir(&invalid).unwrap();
        assert!(store.relocate(&dst, &invalid).unwrap_err().contains("切换目录配置失败"));
        assert!(!dst.join("data.sqlite").exists());
        assert!(!dst.join("exports/week.md").exists());
        assert!(!dst.join("backups/old.json").exists());
        assert_eq!(store.data_dir(), root.join("src"));
        store.upsert_memo(None, "2026-12-18".into(), "retry".into(), None, None).unwrap();
        store.relocate(&dst, &pointer).unwrap();
        assert_eq!(store.get_day("2026-12-18").unwrap().memos.len(), 2);
        assert_eq!(fs::read(dst.join("exports/week.md")).unwrap(), b"week");
        assert_eq!(fs::read(dst.join("backups/old.json")).unwrap(), b"backup");
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_mcp_writer_blocks_relocation_until_released() {
        let (mut store, dst, pointer, root) = fixture();
        let writer = DataStore::open_mcp_writer(store.data_dir().to_str()).unwrap();
        assert!(store.relocate(&dst, &pointer).is_err());
        assert!(!dst.join("data.sqlite").exists());
        drop(writer);
        store.relocate(&dst, &pointer).unwrap();
        assert_eq!(store.get_day("2026-12-18").unwrap().memos[0].content, "source");
        drop(store);
        fs::remove_dir_all(root).unwrap();
    }
}
