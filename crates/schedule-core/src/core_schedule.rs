use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WeeklyFocus {
    pub id: String,
    pub week_start: String,
    pub title: String,
    pub target_text: Option<String>,
    pub status_note: Option<String>,
    pub is_done: bool,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DailyTask {
    pub id: String,
    pub task_date: String,
    pub start_time: String,
    pub end_time: String,
    pub title: String,
    pub is_done: bool,
    #[serde(default)]
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DailyMemo {
    pub id: String,
    pub memo_date: String,
    pub content: String,
    #[serde(default)]
    pub reminder_time: Option<String>,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersistentGoal {
    pub id: String,
    pub title: String,
    pub current_step: Option<i64>,
    pub total_steps: Option<i64>,
    pub target_text: Option<String>,
    #[serde(default)]
    pub note: String,
    pub status: String,
    pub sort_order: i64,
    pub started_at: String,
    pub closed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

pub fn validate_goal_status(status: &str) -> Result<(), String> {
    match status {
        "active" | "paused" | "done" | "dropped" => Ok(()),
        _ => Err(format!("无效目标状态: {}", status)),
    }
}

pub fn validate_goal_steps(
    current_step: Option<i64>,
    total_steps: Option<i64>,
) -> Result<(Option<i64>, Option<i64>), String> {
    match (current_step, total_steps) {
        (None, None) => Ok((None, None)),
        (Some(_), None) => Err("设置当前进度时必须同时指定总步数".to_string()),
        (cur_opt, Some(total)) => {
            if total < 1 {
                return Err("目标总步数必须大于等于 1".to_string());
            }
            let cur = cur_opt.unwrap_or(0);
            if cur < 0 || cur > total {
                return Err(format!("当前进度({})必须在 0 至 {} 之间", cur, total));
            }
            Ok((Some(cur), Some(total)))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekBundle {
    pub week_start: String,
    pub week_end: String,
    pub focuses: Vec<WeeklyFocus>,
    pub tasks: Vec<DailyTask>,
    pub memos: Vec<DailyMemo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayBundle {
    pub date: String,
    pub tasks: Vec<DailyTask>,
    pub memos: Vec<DailyMemo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub data_dir: String,
    pub db_path: String,
    pub exports_dir: String,
    pub schema_version: i64,
    pub reminder_lead_minutes: i64,
    pub close_to_tray: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupPayload {
    pub exported_at: String,
    pub schema_version: i64,
    pub weekly_focus: Vec<WeeklyFocus>,
    pub daily_task: Vec<DailyTask>,
    pub daily_memo: Vec<DailyMemo>,
    #[serde(default)]
    pub persistent_goals: Vec<PersistentGoal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DueMemoReminder {
    pub memo_id: String,
    pub memo_date: String,
    pub reminder_time: String,
    pub content: String,
    pub lead_minutes: i64,
    pub fired_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncTombstone {
    pub entity_type: String,
    pub entity_id: String,
    pub deleted_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncedSettings {
    pub reminder_lead_minutes: i64,
    #[serde(default)]
    pub reminder_lead_updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncSnapshotV1 {
    pub format_version: i64,
    pub schema_version: i64,
    pub revision: i64,
    pub exported_at: String,
    pub device_id: String,
    pub device_name: String,
    #[serde(default)]
    pub weekly_focus: Vec<WeeklyFocus>,
    #[serde(default)]
    pub daily_task: Vec<DailyTask>,
    #[serde(default)]
    pub daily_memo: Vec<DailyMemo>,
    #[serde(default)]
    pub persistent_goals: Vec<PersistentGoal>,
    #[serde(default)]
    pub tombstones: Vec<SyncTombstone>,
    #[serde(default)]
    pub synced_settings: Option<SyncedSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStateRecord {
    pub device_id: String,
    pub account_sub: Option<String>,
    pub last_synced_account_sub: Option<String>,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
    pub account_avatar_url: Option<String>,
    pub auto_sync_enabled: bool,
    pub sync_interval_secs: i64,
    pub remote_file_id: Option<String>,
    pub remote_md5: Option<String>,
    pub remote_modified_time: Option<String>,
    pub remote_version: Option<String>,
    pub remote_revision: i64,
    pub local_change_seq: i64,
    pub last_synced_seq: i64,
    pub last_sync_at: Option<String>,
    pub last_sync_status: String,
    pub last_sync_error: Option<String>,
    pub reminder_lead_updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAccountProfile {
    pub sub: String,
    pub email: String,
    pub name: String,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusSnapshot {
    pub supported: bool,
    pub state: String,
    pub account: Option<GoogleAccountProfile>,
    pub device_id: String,
    pub device_name: String,
    pub auto_sync_enabled: bool,
    pub sync_interval_secs: i64,
    pub last_sync_at: Option<String>,
    pub pending_changes: i64,
    pub has_remote_file: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DateActivitySummary {
    pub date: String,
    pub task_count: usize,
    pub done_task_count: usize,
    pub memo_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntityCounts {
    pub weekly_focus: usize,
    pub daily_task: usize,
    pub daily_memo: usize,
    #[serde(default)]
    pub persistent_goal: usize,
}

impl SyncEntityCounts {
    pub fn total(&self) -> usize {
        self.weekly_focus + self.daily_task + self.daily_memo + self.persistent_goal
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstSyncProbeResult {
    pub local_counts: SyncEntityCounts,
    pub remote_counts: Option<SyncEntityCounts>,
    pub remote_modified_at: Option<String>,
    pub has_local_data: bool,
    pub has_remote_data: bool,
    pub switched_account: bool,
    pub previous_account_sub: Option<String>,
    pub needs_user_choice: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FirstSyncStrategy {
    Merge,
    PreferRemote,
    PreferLocal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResultSummary {
    pub status: String,
    pub applied_remote_count: usize,
    pub pushed_remote: bool,
    pub revision: i64,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncDataUpdatedEvent {
    pub applied_remote_count: usize,
    pub synced_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FreeSlot {
    pub start_time: String,
    pub end_time: String,
    pub duration_minutes: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DayFreeSlots {
    pub date: String,
    pub free_slots: Vec<FreeSlot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRangeSummary {
    pub focus_total: usize,
    pub focus_done: usize,
    pub task_total: usize,
    pub task_done: usize,
    pub memo_total: usize,
    pub active_goal_total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRangeResult {
    pub start_date: String,
    pub end_date: String,
    pub weekly_focus: Vec<WeeklyFocus>,
    pub daily_tasks: Vec<DailyTask>,
    pub daily_memos: Vec<DailyMemo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_goals: Option<Vec<PersistentGoal>>,
    pub free_slots_by_date: Vec<DayFreeSlots>,
    pub summary: ScheduleRangeSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchScheduleResult {
    pub query: String,
    pub weekly_focus: Vec<WeeklyFocus>,
    pub daily_tasks: Vec<DailyTask>,
    pub daily_memos: Vec<DailyMemo>,
    pub persistent_goals: Vec<PersistentGoal>,
    pub total_matches: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfinishedItemsResult {
    pub before_date: String,
    pub start_date: String,
    pub weekly_focus: Vec<WeeklyFocus>,
    pub daily_tasks: Vec<DailyTask>,
    pub persistent_goals: Vec<PersistentGoal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfigInfo {
    pub binary_path: String,
    pub binary_exists: bool,
    pub data_dir: String,
    pub config_snippet: String,
}

pub fn build_fired_key(memo_date: &str, reminder_time: &str, lead_minutes: i64) -> String {
    format!("{}|{}|{}", memo_date, reminder_time, lead_minutes)
}

/// Checks whether a scheduled memo reminder falls within `[event_dt - lead_minutes, event_dt + 60s]`.
pub fn is_reminder_due_at(
    memo_date: &str,
    reminder_time: &str,
    lead_minutes: i64,
    now_local: NaiveDateTime,
) -> Result<bool, String> {
    let date = NaiveDate::parse_from_str(memo_date, "%Y-%m-%d")
        .map_err(|_| format!("无效备忘日期: {}", memo_date))?;
    let time = NaiveTime::parse_from_str(reminder_time, "%H:%M")
        .map_err(|_| format!("无效提醒时间: {}", reminder_time))?;
    let event_dt = date.and_time(time);
    let trigger_dt = event_dt - chrono::Duration::minutes(lead_minutes);
    let expiry_dt = event_dt + chrono::Duration::seconds(60);
    Ok(now_local >= trigger_dt && now_local <= expiry_dt)
}

/// Parses a single time token in `H`, `HH`, `H:MM`, `HH:MM`, or `H.MM`/`HH.MM` format into normalized `HH:MM`.
pub fn parse_time_part(raw: &str) -> Result<(String, u32), String> {
    let normalized_colon = raw.trim().replace(['：', '.', '。'], ":");
    let trimmed = normalized_colon.as_str();
    if trimmed.is_empty() {
        return Err("时间不能为空".to_string());
    }

    let (hour_str, min_str) = match trimmed.split_once(':') {
        Some((h, m)) => {
            if m.len() != 2 || !m.chars().all(|c| c.is_ascii_digit()) {
                return Err(format!("无效分钟格式「{}」，应为两位数字", trimmed));
            }
            (h, m)
        }
        None => (trimmed, "00"),
    };

    if hour_str.is_empty() || hour_str.len() > 2 || !hour_str.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("无效小时格式「{}」", trimmed));
    }

    let hour: u32 = hour_str
        .parse()
        .map_err(|_| format!("无效小时「{}」", trimmed))?;
    let minute: u32 = min_str
        .parse()
        .map_err(|_| format!("无效分钟「{}」", trimmed))?;

    if hour > 23 {
        return Err(format!("小时「{}」超出 0-23 范围（不支持跨天）", hour));
    }
    if minute > 59 {
        return Err(format!("分钟「{}」超出 00-59 范围", minute));
    }

    let normalized = format!("{:02}:{:02}", hour, minute);
    Ok((normalized, hour * 60 + minute))
}

fn format_minutes_hhmm(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Computes available free time slots (>= 15 minutes) within `[window_start, window_end]`
/// by subtracting unfinished daily tasks (`is_done == false`).
pub fn compute_free_slots(
    tasks: &[DailyTask],
    window_start: &str,
    window_end: &str,
) -> Result<Vec<FreeSlot>, String> {
    let (_, ws) = parse_time_part(window_start)?;
    let (_, we) = parse_time_part(window_end)?;
    if we <= ws {
        return Err("空闲时段窗口结束时间必须晚于起始时间".to_string());
    }

    let mut busy: Vec<(u32, u32)> = Vec::new();
    for task in tasks {
        if task.is_done {
            continue;
        }
        let Ok((_, s)) = parse_time_part(&task.start_time) else {
            continue;
        };
        let Ok((_, e)) = parse_time_part(&task.end_time) else {
            continue;
        };
        if e <= ws || s >= we || e <= s {
            continue;
        }
        busy.push((s.max(ws), e.min(we)));
    }

    busy.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (s, e) in busy {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }

    let mut slots = Vec::new();
    let mut cursor = ws;
    for (s, e) in merged {
        if s > cursor {
            let dur = s - cursor;
            if dur >= 15 {
                slots.push(FreeSlot {
                    start_time: format_minutes_hhmm(cursor),
                    end_time: format_minutes_hhmm(s),
                    duration_minutes: dur,
                });
            }
        }
        if e > cursor {
            cursor = e;
        }
    }
    if we > cursor {
        let dur = we - cursor;
        if dur >= 15 {
            slots.push(FreeSlot {
                start_time: format_minutes_hhmm(cursor),
                end_time: format_minutes_hhmm(we),
                duration_minutes: dur,
            });
        }
    }

    Ok(slots)
}

/// Finds unfinished tasks on the same day that overlap with `[start_min, end_min)`,
/// excluding `exclude_id` (so editing an existing task does not conflict with itself).
pub fn find_overlapping_tasks(
    tasks: &[DailyTask],
    start_min: u32,
    end_min: u32,
    exclude_id: Option<&str>,
) -> Vec<DailyTask> {
    let mut conflicts = Vec::new();
    for task in tasks {
        if task.is_done {
            continue;
        }
        if let Some(ex) = exclude_id {
            if task.id == ex {
                continue;
            }
        }
        if let (Ok((_, ts)), Ok((_, te))) =
            (parse_time_part(&task.start_time), parse_time_part(&task.end_time))
        {
            if ts < end_min && start_min < te {
                conflicts.push(task.clone());
            }
        }
    }
    conflicts
}

fn parse_chinese_or_standard_time(raw: &str) -> Result<(String, u32), String> {
    let trimmed = raw.trim();
    if let Some((h_part, m_part)) = trimmed.split_once('点') {
        let h_str = h_part.trim();
        let m_raw = m_part.trim().trim_end_matches('分');
        let normalized_token = if m_raw.is_empty() {
            h_str.to_string()
        } else if m_raw == "半" {
            format!("{}:30", h_str)
        } else if m_raw.len() == 1 && m_raw.chars().all(|c| c.is_ascii_digit()) {
            format!("{}:0{}", h_str, m_raw)
        } else {
            format!("{}:{}", h_str, m_raw)
        };
        return parse_time_part(&normalized_token);
    }
    parse_time_part(trimmed)
}

/// Extracts an optional trailing `@time` (e.g. `开会 @9:00`, `复盘 @14.30`, `提醒 @9点半`)
/// from a memo content string and strips the suffix so the desktop UI does not duplicate `@time`.
pub fn extract_trailing_memo_reminder(raw_content: &str) -> (String, Option<String>) {
    let trimmed = raw_content.trim();
    if trimmed.is_empty() {
        return (String::new(), None);
    }

    let at_idx = trimmed.rfind(['@', '＠']);
    let Some(idx) = at_idx else {
        return (trimmed.to_string(), None);
    };

    let at_char_len = trimmed[idx..]
        .chars()
        .next()
        .map(|c| c.len_utf8())
        .unwrap_or(1);
    let token = trimmed[idx + at_char_len..].trim();
    if token.is_empty() || token.chars().any(char::is_whitespace) {
        return (trimmed.to_string(), None);
    }

    let before = trimmed[..idx].trim_end();
    if before.is_empty() {
        return (trimmed.to_string(), None);
    }

    match parse_chinese_or_standard_time(token) {
        Ok((normalized, _)) => (before.to_string(), Some(normalized)),
        Err(_) => (trimmed.to_string(), None),
    }
}

/// Parses a time range like `9-10` or `10:30-11:30`. Enforces `end > start` on the same day.
#[allow(dead_code)]
pub fn parse_time_range(raw: &str) -> Result<(String, String), String> {
    let normalized_dash = raw.trim().replace(['－', '–'], "-");
    let trimmed = normalized_dash.as_str();
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() != 2 {
        return Err("时间段格式应为「起始-结束」，例如 9-10 或 10:30-11:30".to_string());
    }

    let (start_str, start_min) = parse_time_part(parts[0])?;
    let (end_str, end_min) = parse_time_part(parts[1])?;

    if end_min <= start_min {
        return Err("结束时间必须晚于起始时间，且不支持跨天".to_string());
    }

    Ok((start_str, end_str))
}

/// Strips an optional leading todo marker (`【】`, `【 】`, `【x】`, `【√】`, `[]`, `[x]`).
#[allow(dead_code)]
pub fn extract_todo_prefix(raw: &str) -> (bool, bool, &str) {
    let trimmed = raw.trim_start();
    let pairs = [("【", '】'), ("[", ']')];
    for (open, close) in pairs {
        if let Some(after_open) = trimmed.strip_prefix(open) {
            if let Some(close_idx) = after_open.find(close) {
                let inner = after_open[..close_idx].trim();
                let is_valid_marker =
                    inner.is_empty() || matches!(inner, "x" | "X" | "√" | "✓");
                if is_valid_marker {
                    let rest = after_open[close_idx + close.len_utf8()..].trim_start();
                    return (true, !inner.is_empty(), rest);
                }
            }
        }
    }
    (false, false, raw)
}

/// Parses a shorthand line `【】9-10｜周会` or `9-10|周会` by splitting at the first `|` or `｜`.
#[allow(dead_code)]
pub fn parse_shorthand_task(raw: &str) -> Result<(String, String, String), String> {
    let (has_prefix, _is_done, rest) = extract_todo_prefix(raw);
    let (time_part, title_part) = rest
        .split_once(|c| c == '|' || c == '｜')
        .ok_or_else(|| {
            if has_prefix {
                "待办需包含时间段，格式：【】9-10｜任务名".to_string()
            } else {
                "请使用「【】9-10｜任务名」或「9-10|任务名」格式".to_string()
            }
        })?;

    let (start_time, end_time) = parse_time_range(time_part)?;
    let title = title_part.trim();
    if title.is_empty() {
        return Err("任务名称不能为空".to_string());
    }

    Ok((start_time, end_time, title.to_string()))
}

#[derive(Debug, PartialEq)]
#[allow(dead_code)]
pub struct ParsedWeeklyFocus {
    pub title: String,
    pub target_text: Option<String>,
    pub status_note: Option<String>,
    pub is_done: bool,
}

/// Parses `【】任务名 @目标时间 - 状态备注` (also supports `（目标时间）` and `//状态备注`).
#[allow(dead_code)]
pub fn parse_weekly_focus_line(raw: &str) -> Result<ParsedWeeklyFocus, String> {
    let (has_prefix, is_done, rest) = extract_todo_prefix(raw);
    if !has_prefix {
        return Err("周重点请以「【】」开头，格式：【】任务名 @目标时间 - 状态备注".to_string());
    }

    let mut main_part = rest.to_string();
    let mut status_note: Option<String> = None;

    for sep in [" - ", " － ", " //", "//"] {
        if let Some(idx) = rest.find(sep) {
            let before = &rest[..idx];
            if sep.starts_with(' ')
                || before.chars().last().map(|c| c.is_whitespace()).unwrap_or(true)
            {
                main_part = before.to_string();
                let note = rest[idx + sep.len()..].trim().to_string();
                if !note.is_empty() {
                    status_note = Some(note);
                }
                break;
            }
        }
    }

    let mut title_part = main_part.trim().to_string();
    let mut target_text: Option<String> = None;

    if let Some(at_pos) = main_part.find('@') {
        let after_at = &main_part[at_pos + 1..];
        let token_len = after_at
            .find(char::is_whitespace)
            .unwrap_or(after_at.len());
        let token = after_at[..token_len].trim();
        if !token.is_empty() {
            target_text = Some(token.to_string());
            let mut combined = String::new();
            combined.push_str(main_part[..at_pos].trim_end());
            combined.push(' ');
            combined.push_str(after_at[token_len..].trim_start());
            title_part = combined.trim().to_string();
        }
    }

    if title_part.is_empty() {
        return Err("周重点任务名不能为空".to_string());
    }

    Ok(ParsedWeeklyFocus {
        title: title_part,
        target_text,
        status_note,
        is_done,
    })
}

/// Computes the Monday `YYYY-MM-DD` for the week containing `date_str`.
pub fn week_start_of(date_str: &str) -> Result<String, String> {
    let date = NaiveDate::parse_from_str(date_str, "%Y-%m-%d")
        .map_err(|_| format!("无效日期格式「{}」，应为 YYYY-MM-DD", date_str))?;
    let offset = date.weekday().num_days_from_monday() as i64;
    let monday = date - chrono::Duration::days(offset);
    Ok(monday.format("%Y-%m-%d").to_string())
}

pub fn week_end_of(week_start_str: &str) -> Result<String, String> {
    let monday = NaiveDate::parse_from_str(week_start_str, "%Y-%m-%d")
        .map_err(|_| format!("无效周一日期「{}」", week_start_str))?;
    let sunday = monday + chrono::Duration::days(6);
    Ok(sunday.format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_task(id: &str, start: &str, end: &str, is_done: bool) -> DailyTask {
        DailyTask {
            id: id.to_string(),
            task_date: "2026-12-16".to_string(),
            start_time: start.to_string(),
            end_time: end.to_string(),
            title: id.to_string(),
            is_done,
            sort_order: 0,
            created_at: "2026-12-16T00:00:00Z".to_string(),
            updated_at: "2026-12-16T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn test_parse_time_part() {
        assert_eq!(parse_time_part("9").unwrap(), ("09:00".to_string(), 540));
        assert_eq!(parse_time_part("09").unwrap(), ("09:00".to_string(), 540));
        assert_eq!(parse_time_part("9:05").unwrap(), ("09:05".to_string(), 545));
        assert_eq!(parse_time_part("10:30").unwrap(), ("10:30".to_string(), 630));
        assert_eq!(parse_time_part("10.30").unwrap(), ("10:30".to_string(), 630));
        assert_eq!(parse_time_part("9.05").unwrap(), ("09:05".to_string(), 545));
        assert!(parse_time_part("9.5").is_err());
        assert!(parse_time_part("24:00").is_err());
        assert!(parse_time_part("9:60").is_err());
    }

    #[test]
    fn test_compute_free_slots_merges_clamps_and_filters_short_gaps() {
        let tasks = vec![
            // Outside window / early overlap
            mk_task("early", "07:00", "08:30", false),
            // 10-minute gap (08:30-08:40) should be filtered out (<15m)
            mk_task("t1", "08:40", "10:00", false),
            // Overlapping with t1
            mk_task("t2", "09:30", "11:00", false),
            // Completed task must NOT block free time
            mk_task("done", "12:00", "14:00", true),
            // Late task extending past 22:00
            mk_task("late", "21:30", "23:00", false),
        ];
        let slots = compute_free_slots(&tasks, "08:00", "22:00").unwrap();
        assert_eq!(
            slots,
            vec![FreeSlot {
                start_time: "11:00".to_string(),
                end_time: "21:30".to_string(),
                duration_minutes: 630,
            }]
        );
    }

    #[test]
    fn test_find_overlapping_tasks_excludes_done_and_self() {
        let tasks = vec![
            mk_task("a", "09:00", "10:00", false),
            mk_task("b", "10:00", "11:00", false),
            mk_task("c", "09:30", "10:30", true),
        ];
        // Touching boundary 10:00-11:00 does not overlap with 09:00-10:00
        let c1 = find_overlapping_tasks(&tasks, 600, 660, Some("b"));
        assert!(c1.is_empty());

        // Overlaps with a, ignores completed c
        let c2 = find_overlapping_tasks(&tasks, 570, 630, None);
        assert_eq!(c2.len(), 2);
        assert_eq!(c2[0].id, "a");
        assert_eq!(c2[1].id, "b");

        // Excluding "a" leaves only "b"
        let c3 = find_overlapping_tasks(&tasks, 570, 630, Some("a"));
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].id, "b");
    }

    #[test]
    fn test_extract_trailing_memo_reminder() {
        assert_eq!(
            extract_trailing_memo_reminder("产品评审 @9:00"),
            ("产品评审".to_string(), Some("09:00".to_string()))
        );
        assert_eq!(
            extract_trailing_memo_reminder("团队站会 @14.30"),
            ("团队站会".to_string(), Some("14:30".to_string()))
        );
        assert_eq!(
            extract_trailing_memo_reminder("晚间复盘 ＠9点半"),
            ("晚间复盘".to_string(), Some("09:30".to_string()))
        );
        assert_eq!(
            extract_trailing_memo_reminder("联系 alice@example.com"),
            ("联系 alice@example.com".to_string(), None)
        );
        assert_eq!(
            extract_trailing_memo_reminder("普通备忘"),
            ("普通备忘".to_string(), None)
        );
    }

    #[test]
    fn test_week_start_of() {
        assert_eq!(week_start_of("2026-11-23").unwrap(), "2026-11-23");
        assert_eq!(week_start_of("2026-11-25").unwrap(), "2026-11-23");
        assert_eq!(week_start_of("2026-11-29").unwrap(), "2026-11-23");
    }

    #[test]
    fn test_reminder_window_ontime_cross_midnight_and_expiry() {
        let dt = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();

        assert!(!is_reminder_due_at("2026-11-27", "09:00", 0, dt("2026-11-27 08:59:59")).unwrap());
        assert!(is_reminder_due_at("2026-11-27", "09:00", 0, dt("2026-11-27 09:00:07")).unwrap());
        assert!(is_reminder_due_at("2026-11-27", "09:00", 0, dt("2026-11-27 09:01:00")).unwrap());
        assert!(!is_reminder_due_at("2026-11-27", "09:00", 0, dt("2026-11-27 09:01:01")).unwrap());

        assert!(is_reminder_due_at("2026-11-28", "00:05", 10, dt("2026-11-27 23:55:04")).unwrap());
        assert!(!is_reminder_due_at("2026-11-28", "00:05", 10, dt("2026-11-27 23:54:59")).unwrap());
        assert!(is_reminder_due_at("2026-11-28", "10:00", 1440, dt("2026-11-27 10:00:08")).unwrap());
    }
}
