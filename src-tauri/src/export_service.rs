use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate, Weekday};

use crate::core_schedule::{BackupPayload, PersistentGoal, WeekBundle};

fn weekday_cn(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    }
}

pub fn render_week_markdown(
    week: &WeekBundle,
    active_goals: &[PersistentGoal],
) -> Result<String, String> {
    let start_date = NaiveDate::parse_from_str(&week.week_start, "%Y-%m-%d")
        .map_err(|_| format!("无效周起点日期: {}", week.week_start))?;

    let mut lines: Vec<String> = Vec::new();
    lines.push(format!("# {} 所在周", week.week_start));

    if !active_goals.is_empty() {
        lines.push(String::new());
        lines.push("## 跨周目标（进行中）".to_string());
        for goal in active_goals {
            let progress = match (goal.current_step, goal.total_steps) {
                (Some(c), Some(t)) => format!(" [{}/{}]", c, t),
                _ => String::new(),
            };
            let target = goal
                .target_text
                .as_ref()
                .map(|t| format!("（{}）", t))
                .unwrap_or_default();
            let note = if goal.note.trim().is_empty() {
                String::new()
            } else {
                format!(" — {}", goal.note.trim())
            };
            lines.push(format!("- [ ] {}{}{}{}", goal.title, progress, target, note));
        }
    }

    lines.push(String::new());
    lines.push("## 周重点待办".to_string());

    if week.focuses.is_empty() {
        lines.push("- （暂无重点待办）".to_string());
    } else {
        for focus in &week.focuses {
            let mark = if focus.is_done { "x" } else { " " };
            let target = focus
                .target_text
                .as_ref()
                .map(|t| format!("（{}）", t))
                .unwrap_or_default();
            let note = focus
                .status_note
                .as_ref()
                .map(|n| format!("  {}", n))
                .unwrap_or_default();
            lines.push(format!("- [{}] {}{}{}", mark, focus.title, target, note));
        }
    }

    for offset in 0..7 {
        let day = start_date + chrono::Duration::days(offset);
        let date_str = day.format("%Y-%m-%d").to_string();
        let mm_dd = day.format("%m-%d").to_string();
        let wd = weekday_cn(day.weekday());

        lines.push(String::new());
        lines.push(format!("## {} {}", mm_dd, wd));

        let day_tasks: Vec<_> = week
            .tasks
            .iter()
            .filter(|t| t.task_date == date_str)
            .collect();
        let day_memos: Vec<_> = week
            .memos
            .iter()
            .filter(|m| m.memo_date == date_str)
            .collect();

        if day_tasks.is_empty() && day_memos.is_empty() {
            lines.push("- （无日程记录）".to_string());
            continue;
        }

        for task in day_tasks {
            let mark = if task.is_done { "x" } else { " " };
            lines.push(format!(
                "- [{}] {}-{} {}",
                mark, task.start_time, task.end_time, task.title
            ));
        }
        for memo in day_memos {
            let reminder = memo
                .reminder_time
                .as_ref()
                .map(|t| format!(" @{}", t))
                .unwrap_or_default();
            lines.push(format!("  - {}{}", memo.content, reminder));
        }
    }

    lines.push(String::new());
    Ok(lines.join("\n"))
}

pub fn write_week_markdown(
    exports_dir: &PathBuf,
    week: &WeekBundle,
    active_goals: &[PersistentGoal],
) -> Result<String, String> {
    fs::create_dir_all(exports_dir).map_err(|e| format!("创建导出目录失败: {}", e))?;
    let content = render_week_markdown(week, active_goals)?;
    let target_path = exports_dir.join(format!("{}.md", week.week_start));
    fs::write(&target_path, content.as_bytes())
        .map_err(|e| format!("写入 Markdown 文件失败: {}", e))?;
    Ok(target_path.to_string_lossy().to_string())
}

pub fn write_json_backup(exports_dir: &PathBuf, payload: &BackupPayload) -> Result<String, String> {
    fs::create_dir_all(exports_dir).map_err(|e| format!("创建导出目录失败: {}", e))?;
    let json = serde_json::to_string_pretty(payload)
        .map_err(|e| format!("序列化 JSON 备份失败: {}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let target_path = exports_dir.join(format!("backup-{}.json", stamp));
    fs::write(&target_path, json.as_bytes())
        .map_err(|e| format!("写入 JSON 备份失败: {}", e))?;
    Ok(target_path.to_string_lossy().to_string())
}

/// Writes a pre-sync safety snapshot to `<data_dir>/backups/pre-sync-YYYYMMDD-HHMMSS.json`
/// and retains at most the 5 most recent `pre-sync-*.json` backups.
pub fn write_pre_sync_backup(backups_dir: &Path, payload: &BackupPayload) -> Result<String, String> {
    fs::create_dir_all(backups_dir).map_err(|e| format!("创建同步备份目录失败: {}", e))?;
    let json = serde_json::to_string_pretty(payload)
        .map_err(|e| format!("序列化同步安全备份失败: {}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut target_path = backups_dir.join(format!("pre-sync-{}.json", stamp));
    if target_path.exists() {
        let millis = chrono::Local::now().timestamp_subsec_millis();
        target_path = backups_dir.join(format!("pre-sync-{}-{:03}.json", stamp, millis));
    }
    fs::write(&target_path, json.as_bytes())
        .map_err(|e| format!("写入同步安全备份失败: {}", e))?;

    if let Ok(entries) = fs::read_dir(backups_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.starts_with("pre-sync-") && s.ends_with(".json"))
                        .unwrap_or(false)
            })
            .collect();
        files.sort_by(|a, b| {
            let name_a = a.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let name_b = b.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name_b.cmp(name_a)
        });
        for stale in files.into_iter().skip(5) {
            let _ = fs::remove_file(stale);
        }
    }

    Ok(target_path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn test_write_pre_sync_backup_keeps_latest_five() {
        let dir = std::env::temp_dir().join(format!("ls_presync_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        for i in 1..=6 {
            let p = dir.join(format!("pre-sync-20261201-00000{}.json", i));
            fs::write(&p, b"{}").unwrap();
        }
        let payload = BackupPayload {
            exported_at: "2026-12-03T00:00:00Z".to_string(),
            schema_version: 5,
            weekly_focus: vec![],
            daily_task: vec![],
            daily_memo: vec![],
            persistent_goals: vec![],
        };
        let written = write_pre_sync_backup(&dir, &payload).unwrap();
        assert!(Path::new(&written).exists());

        let count = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .map(|s| s.starts_with("pre-sync-") && s.ends_with(".json"))
                    .unwrap_or(false)
            })
            .count();
        assert_eq!(count, 5);
        let _ = fs::remove_dir_all(&dir);
    }
}
