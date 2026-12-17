use std::io::{BufRead, Write};

use chrono::Local;
use serde_json::{json, Value};

use crate::core_schedule::{
    compute_free_slots, extract_trailing_memo_reminder, find_overlapping_tasks, parse_time_part,
    week_start_of,
};
use crate::data_store::DataStore;

const SERVER_NAME: &str = "local-schedule-mcp";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const SUPPORTED_PROTOCOL_VERSIONS: [&str; 2] = ["2025-03-26", "2024-11-05"];

const SERVER_INSTRUCTIONS: &str = "LocalSchedule 本地日程 MCP 服务。所有日期使用 YYYY-MM-DD，时间使用 24 小时制 HH:MM。排程前请优先调用 get_schedule_range 查看当日 freeSlots；upsert_daily_task 与 move_daily_task 默认开启防冲突校验（allowOverlap=false），如遇时间重叠会返回冲突任务与可用空隙。所有只读工具均附带 localToday / localNow / currentWeekStart 作为本机时间锚点。";

pub struct McpServer {
    data_dir_override: Option<String>,
}

impl McpServer {
    pub fn new(data_dir_override: Option<String>) -> Self {
        Self { data_dir_override }
    }

    pub fn run_stdio(&self) -> Result<(), String> {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut reader = stdin.lock();
        let mut writer = stdout.lock();
        self.run_io(&mut reader, &mut writer)
    }

    pub fn run_io<R: BufRead, W: Write>(
        &self,
        reader: &mut R,
        writer: &mut W,
    ) -> Result<(), String> {
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = reader
                .read_line(&mut line)
                .map_err(|e| format!("读取 stdin 失败: {}", e))?;
            if bytes == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(resp) = self.handle_raw_line(trimmed) {
                let encoded =
                    serde_json::to_string(&resp).map_err(|e| format!("序列化响应失败: {}", e))?;
                writeln!(writer, "{}", encoded)
                    .map_err(|e| format!("写入 stdout 失败: {}", e))?;
                writer
                    .flush()
                    .map_err(|e| format!("刷新 stdout 失败: {}", e))?;
            }
        }
        Ok(())
    }

    pub fn handle_raw_line(&self, raw: &str) -> Option<Value> {
        let req: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(e) => {
                return Some(json_rpc_error(
                    Value::Null,
                    -32700,
                    &format!("JSON 解析失败: {}", e),
                ));
            }
        };
        self.handle_message(&req)
    }

    pub fn handle_message(&self, req: &Value) -> Option<Value> {
        let Some(obj) = req.as_object() else {
            return Some(json_rpc_error(Value::Null, -32600, "无效的 JSON-RPC 请求体"));
        };

        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(|v| v.as_str()) else {
            return id.map(|req_id| json_rpc_error(req_id, -32600, "缺少 method 字段"));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // Notifications have no id and must not produce a response.
        if id.is_none() {
            if method == "notifications/initialized" || method == "notifications/cancelled" {
                return None;
            }
            return None;
        }
        let req_id = id.unwrap_or(Value::Null);

        match method {
            "initialize" => Some(self.handle_initialize(req_id, &params)),
            "ping" => Some(json_rpc_result(req_id, json!({}))),
            "tools/list" => Some(json_rpc_result(req_id, json!({ "tools": tool_definitions() }))),
            "tools/call" => Some(self.handle_tools_call(req_id, &params)),
            _ => Some(json_rpc_error(
                req_id,
                -32601,
                &format!("不支持的方法: {}", method),
            )),
        }
    }

    fn handle_initialize(&self, id: Value, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(|v| v.as_str())
            .unwrap_or("2024-11-05");
        let negotiated = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
            requested
        } else {
            "2024-11-05"
        };

        json_rpc_result(
            id,
            json!({
                "protocolVersion": negotiated,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "version": SERVER_VERSION
                },
                "instructions": SERVER_INSTRUCTIONS
            }),
        )
    }

    fn handle_tools_call(&self, id: Value, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(|v| v.as_str()) else {
            return json_rpc_error(id, -32602, "tools/call 缺少工具名称 name");
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let is_readonly_tool = matches!(
            name,
            "get_schedule_range"
                | "search_schedule"
                | "get_unfinished_items"
                | "list_persistent_goals"
        );
        let is_write_tool = matches!(
            name,
            "upsert_weekly_focus"
                | "upsert_daily_task"
                | "move_daily_task"
                | "upsert_daily_memo"
                | "upsert_persistent_goal"
                | "transition_goal_status"
                | "toggle_item_done"
                | "delete_item"
        );

        if !is_readonly_tool && !is_write_tool {
            return json_rpc_error(id, -32602, &format!("未知工具: {}", name));
        }

        // Open a short-lived DataStore per call so long-running Agent processes never hold
        // SQLite file handles across desktop `update_data_dir` relocations.
        // Read-only tools use a strictly read-only SQLite connection so sandboxed/read-only
        // Agents never fail on directory creation, migrations, or settings writes.
        let result = if is_readonly_tool {
            let store = match DataStore::initialize_readonly_with_override(
                self.data_dir_override.as_deref(),
            ) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("[local-schedule-mcp] 只读打开本地数据库失败: {}", err);
                    return json_rpc_result(id, tool_error_payload(json!({ "error": err })));
                }
            };
            match name {
                "get_schedule_range" => self.tool_get_schedule_range(&store, &args),
                "search_schedule" => self.tool_search_schedule(&store, &args),
                "get_unfinished_items" => self.tool_get_unfinished_items(&store, &args),
                "list_persistent_goals" => self.tool_list_persistent_goals(&store, &args),
                _ => unreachable!(),
            }
        } else {
            let (mut store, _write_guard) =
                match DataStore::open_mcp_writer(self.data_dir_override.as_deref()) {
                    Ok(s) => s,
                    Err(err) => {
                        eprintln!("[local-schedule-mcp] 打开本地数据库失败: {}", err);
                        return json_rpc_result(id, tool_error_payload(json!({ "error": err })));
                    }
                };
            match name {
                "upsert_weekly_focus" => self.tool_upsert_weekly_focus(&mut store, &args),
                "upsert_daily_task" => self.tool_upsert_daily_task(&mut store, &args),
                "move_daily_task" => self.tool_move_daily_task(&mut store, &args),
                "upsert_daily_memo" => self.tool_upsert_daily_memo(&mut store, &args),
                "upsert_persistent_goal" => self.tool_upsert_persistent_goal(&mut store, &args),
                "transition_goal_status" => self.tool_transition_goal_status(&mut store, &args),
                "toggle_item_done" => self.tool_toggle_item_done(&mut store, &args),
                "delete_item" => self.tool_delete_item(&mut store, &args),
                _ => unreachable!(),
            }
        };

        match result {
            Ok(payload) => json_rpc_result(id, tool_ok_payload(payload)),
            Err(err_payload) => json_rpc_result(id, tool_error_payload(err_payload)),
        }
    }

    fn tool_get_schedule_range(
        &self,
        store: &DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let start_date = required_str(args, "startDate")?;
        let end_date = required_str(args, "endDate")?;
        let include_active_goals = optional_bool(args, "includeActiveGoals", true);

        let res = store
            .query_schedule_range(start_date, end_date, include_active_goals)
            .map_err(err_json)?;
        let mut val = serde_json::to_value(res).map_err(|e| err_json(e.to_string()))?;
        attach_time_anchor(&mut val);
        Ok(val)
    }

    fn tool_search_schedule(&self, store: &DataStore, args: &Value) -> Result<Value, Value> {
        let query = required_str(args, "query")?;
        let start_date = optional_str(args, "startDate");
        let end_date = optional_str(args, "endDate");
        let include_goals = optional_bool(args, "includeGoals", true);
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(30);

        let res = store
            .search_schedule(
                query,
                start_date.as_deref(),
                end_date.as_deref(),
                include_goals,
                limit,
            )
            .map_err(err_json)?;
        let mut val = serde_json::to_value(res).map_err(|e| err_json(e.to_string()))?;
        attach_time_anchor(&mut val);
        Ok(val)
    }

    fn tool_get_unfinished_items(
        &self,
        store: &DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let default_today = Local::now().format("%Y-%m-%d").to_string();
        let before_date = optional_str(args, "beforeDate").unwrap_or(default_today);
        let days_back = args
            .get("daysBack")
            .and_then(|v| v.as_i64())
            .unwrap_or(30);
        let include_focus = optional_bool(args, "includeFocus", true);
        let include_tasks = optional_bool(args, "includeTasks", true);
        let include_goals = optional_bool(args, "includeGoals", true);

        let res = store
            .query_unfinished_items(
                &before_date,
                days_back,
                include_focus,
                include_tasks,
                include_goals,
            )
            .map_err(err_json)?;
        let mut val = serde_json::to_value(res).map_err(|e| err_json(e.to_string()))?;
        attach_time_anchor(&mut val);
        Ok(val)
    }

    fn tool_list_persistent_goals(
        &self,
        store: &DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let status = optional_str(args, "status");
        let goals = store
            .list_persistent_goals(status.as_deref())
            .map_err(err_json)?;
        let mut val = json!({
            "persistentGoals": goals,
            "count": goals.len()
        });
        attach_time_anchor(&mut val);
        Ok(val)
    }

    fn tool_upsert_weekly_focus(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let id = optional_str(args, "id");
        let existing = match id.as_deref() {
            Some(eid) => store.get_focus_by_id(eid).map_err(err_json)?,
            None => None,
        };
        let week_start = required_str(args, "weekStart")?.to_string();
        let title = required_str(args, "title")?.to_string();
        let target_text = if has_key(args, "targetText") {
            optional_str(args, "targetText")
        } else {
            existing.as_ref().and_then(|e| e.target_text.clone())
        };
        let status_note = if has_key(args, "statusNote") {
            optional_str(args, "statusNote")
        } else {
            existing.as_ref().and_then(|e| e.status_note.clone())
        };
        let is_done = if has_key(args, "isDone") {
            optional_bool(args, "isDone", false)
        } else {
            existing.as_ref().map(|e| e.is_done).unwrap_or(false)
        };

        let saved = store
            .upsert_focus(id, week_start, title, target_text, status_note, is_done, None)
            .map_err(err_json)?;
        serde_json::to_value(saved).map_err(|e| err_json(e.to_string()))
    }

    fn tool_upsert_daily_task(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let tx = store.begin_task_write().map_err(err_json)?;
        let id = optional_str(args, "id");
        let existing = match id.as_deref() {
            Some(eid) => store.get_task_by_id(eid).map_err(err_json)?,
            None => None,
        };
        let task_date = required_str(args, "taskDate")?.to_string();
        let start_time = required_str(args, "startTime")?.to_string();
        let end_time = required_str(args, "endTime")?.to_string();
        let title = required_str(args, "title")?.to_string();
        let is_done = if has_key(args, "isDone") {
            optional_bool(args, "isDone", false)
        } else {
            existing.as_ref().map(|e| e.is_done).unwrap_or(false)
        };
        let allow_overlap = optional_bool(args, "allowOverlap", false);

        let (_, start_min) = parse_time_part(&start_time).map_err(err_json)?;
        let (_, end_min) = parse_time_part(&end_time).map_err(err_json)?;
        if end_min <= start_min {
            return Err(err_json("结束时间必须晚于起始时间，且不支持跨天".to_string()));
        }

        if !allow_overlap && !is_done {
            let day = store.get_day(&task_date).map_err(err_json)?;
            let conflicts =
                find_overlapping_tasks(&day.tasks, start_min, end_min, id.as_deref());
            if !conflicts.is_empty() {
                let free_slots =
                    compute_free_slots(&day.tasks, "08:00", "22:00").unwrap_or_default();
                return Err(json!({
                    "error": format!(
                        "目标时段 {}-{} 与 {} 已有未完成待办冲突，请改用 freeSlots 或经用户确认后传入 allowOverlap=true",
                        start_time, end_time, task_date
                    ),
                    "taskDate": task_date,
                    "conflicts": conflicts,
                    "freeSlots": free_slots
                }));
            }
        }

        let saved = DataStore::upsert_task_tx(&tx, id, task_date, start_time, end_time, title, is_done, None)
            .map_err(err_json)?;
        tx.commit().map_err(|e| err_json(e.to_string()))?;
        serde_json::to_value(saved).map_err(|e| err_json(e.to_string()))
    }

    fn tool_move_daily_task(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let tx = store.begin_task_write().map_err(err_json)?;
        let id = required_str(args, "id")?;
        let target_date = required_str(args, "targetDate")?.to_string();
        let allow_overlap = optional_bool(args, "allowOverlap", false);

        let existing = store
            .get_task_by_id(id)
            .map_err(err_json)?
            .ok_or_else(|| err_json(format!("未找到待办: {}", id)))?;

        if !allow_overlap && !existing.is_done {
            let (_, start_min) = parse_time_part(&existing.start_time).map_err(err_json)?;
            let (_, end_min) = parse_time_part(&existing.end_time).map_err(err_json)?;
            let target_day = store.get_day(&target_date).map_err(err_json)?;
            let conflicts =
                find_overlapping_tasks(&target_day.tasks, start_min, end_min, Some(id));
            if !conflicts.is_empty() {
                let free_slots =
                    compute_free_slots(&target_day.tasks, "08:00", "22:00").unwrap_or_default();
                return Err(json!({
                    "error": format!(
                        "改期至 {} ({}-{}) 与该日已有未完成待办冲突，请改选日期/时段或传入 allowOverlap=true",
                        target_date, existing.start_time, existing.end_time
                    ),
                    "targetDate": target_date,
                    "conflicts": conflicts,
                    "freeSlots": free_slots
                }));
            }
        }

        let moved = DataStore::move_task_to_date_tx(&tx, id, target_date, None)
            .map_err(err_json)?;
        tx.commit().map_err(|e| err_json(e.to_string()))?;
        serde_json::to_value(moved).map_err(|e| err_json(e.to_string()))
    }

    fn tool_upsert_daily_memo(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let id = optional_str(args, "id");
        let existing = match id.as_deref() {
            Some(eid) => store.get_memo_by_id(eid).map_err(err_json)?,
            None => None,
        };
        let memo_date = required_str(args, "memoDate")?.to_string();
        let raw_content = required_str(args, "content")?;
        let has_explicit_reminder = has_key(args, "reminderTime");
        let explicit_reminder = optional_str(args, "reminderTime");

        let (final_content, final_reminder) = if has_explicit_reminder {
            (raw_content.trim().to_string(), explicit_reminder)
        } else {
            let (stripped, extracted) = extract_trailing_memo_reminder(raw_content);
            let merged_reminder = extracted.or_else(|| existing.and_then(|e| e.reminder_time));
            (stripped, merged_reminder)
        };

        let saved = store
            .upsert_memo(id, memo_date, final_content, final_reminder, None)
            .map_err(err_json)?;
        serde_json::to_value(saved).map_err(|e| err_json(e.to_string()))
    }

    fn tool_upsert_persistent_goal(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let id = optional_str(args, "id");
        let existing = match id.as_deref() {
            Some(eid) => store.get_persistent_goal_by_id(eid).map_err(err_json)?,
            None => None,
        };
        let title = required_str(args, "title")?.to_string();
        let current_step = if has_key(args, "currentStep") {
            args.get("currentStep").and_then(|v| v.as_i64())
        } else {
            existing.as_ref().and_then(|e| e.current_step)
        };
        let total_steps = if has_key(args, "totalSteps") {
            args.get("totalSteps").and_then(|v| v.as_i64())
        } else {
            existing.as_ref().and_then(|e| e.total_steps)
        };
        let target_text = if has_key(args, "targetText") {
            optional_str(args, "targetText")
        } else {
            existing.as_ref().and_then(|e| e.target_text.clone())
        };
        let note = if has_key(args, "note") {
            optional_str(args, "note")
        } else {
            existing.as_ref().map(|e| e.note.clone())
        };
        let status = if has_key(args, "status") {
            optional_str(args, "status")
        } else {
            existing.as_ref().map(|e| e.status.clone())
        };

        let saved = store
            .upsert_persistent_goal(
                id,
                title,
                current_step,
                total_steps,
                target_text,
                note,
                status,
                None,
                None,
            )
            .map_err(err_json)?;
        serde_json::to_value(saved).map_err(|e| err_json(e.to_string()))
    }

    fn tool_transition_goal_status(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let id = required_str(args, "id")?;
        let status = required_str(args, "status")?;
        let updated = store.transition_goal_status(id, status).map_err(err_json)?;
        serde_json::to_value(updated).map_err(|e| err_json(e.to_string()))
    }

    fn tool_toggle_item_done(
        &self,
        store: &mut DataStore,
        args: &Value,
    ) -> Result<Value, Value> {
        let entity_type = required_str(args, "entityType")?;
        let id = required_str(args, "id")?;
        let is_done = args
            .get("isDone")
            .and_then(|v| v.as_bool())
            .ok_or_else(|| err_json("缺少布尔参数 isDone".to_string()))?;
        store
            .toggle_item_done(entity_type, id, is_done)
            .map_err(err_json)
    }

    fn tool_delete_item(&self, store: &mut DataStore, args: &Value) -> Result<Value, Value> {
        let entity_type = required_str(args, "entityType")?;
        let id = required_str(args, "id")?;

        let exists = store.entity_exists(entity_type, id).map_err(err_json)?;
        if !exists {
            return Err(err_json(format!("未找到 {} 记录: {}", entity_type, id)));
        }

        match entity_type {
            "focus" => store.delete_focus(id).map_err(err_json)?,
            "task" => store.delete_task(id).map_err(err_json)?,
            "memo" => store.delete_memo(id).map_err(err_json)?,
            "goal" => store.delete_persistent_goal(id).map_err(err_json)?,
            _ => return Err(err_json(format!("不支持的实体类型: {}", entity_type))),
        }

        Ok(json!({
            "deleted": true,
            "entityType": entity_type,
            "id": id
        }))
    }
}

fn attach_time_anchor(val: &mut Value) {
    let now = Local::now();
    let today = now.format("%Y-%m-%d").to_string();
    let now_str = now.format("%Y-%m-%d %H:%M").to_string();
    let week_start = week_start_of(&today).unwrap_or_else(|_| today.clone());
    if let Some(obj) = val.as_object_mut() {
        obj.insert("localToday".to_string(), Value::String(today));
        obj.insert("localNow".to_string(), Value::String(now_str));
        obj.insert("currentWeekStart".to_string(), Value::String(week_start));
    }
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, Value> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err_json(format!("缺少必填字符串参数 {}", key)))
}

fn has_key(args: &Value, key: &str) -> bool {
    args.as_object().map(|m| m.contains_key(key)).unwrap_or(false)
}

fn optional_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn optional_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn err_json(msg: String) -> Value {
    json!({ "error": msg })
}

fn json_rpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn json_rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

fn tool_ok_payload(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [
            {
                "type": "text",
                "text": text
            }
        ],
        "isError": false
    })
}

fn tool_error_payload(payload: Value) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [
            {
                "type": "text",
                "text": text
            }
        ],
        "isError": true
    })
}

pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_schedule_range",
            "description": "查询指定日期区间内的周重点、日待办、日备忘、可选活跃跨周目标、统计摘要及每日 08:00-22:00 空闲时段（freeSlots），最大跨度 62 天。",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "startDate": { "type": "string", "description": "起始日期，YYYY-MM-DD" },
                    "endDate": { "type": "string", "description": "结束日期，YYYY-MM-DD" },
                    "includeActiveGoals": { "type": "boolean", "description": "是否附带当前进行中跨周目标，默认 true" }
                },
                "required": ["startDate", "endDate"]
            }
        }),
        json!({
            "name": "search_schedule",
            "description": "按关键词检索周重点、日待办、日备忘及跨周目标（大小写不敏感）。",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "检索关键词" },
                    "startDate": { "type": "string", "description": "可选起始日期 YYYY-MM-DD" },
                    "endDate": { "type": "string", "description": "可选结束日期 YYYY-MM-DD" },
                    "includeGoals": { "type": "boolean", "description": "是否检索跨周目标，默认 true" },
                    "limit": { "type": "integer", "description": "返回条数上限（1-100），默认 30" }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "get_unfinished_items",
            "description": "汇总截止指定日期前尚未完成的周重点、日待办以及进行中/暂搁的跨周目标，便于顺延与复盘。",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "beforeDate": { "type": "string", "description": "截止日期 YYYY-MM-DD，默认本机今天" },
                    "daysBack": { "type": "integer", "description": "向前回溯天数（1-180），默认 30" },
                    "includeFocus": { "type": "boolean", "description": "是否包含周重点，默认 true" },
                    "includeTasks": { "type": "boolean", "description": "是否包含日待办，默认 true" },
                    "includeGoals": { "type": "boolean", "description": "是否包含跨周目标，默认 true" }
                }
            }
        }),
        json!({
            "name": "list_persistent_goals",
            "description": "列出跨周目标（可按 active / paused / done / dropped 状态过滤）。",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["active", "paused", "done", "dropped"],
                        "description": "可选状态过滤，不传则返回全量"
                    }
                }
            }
        }),
        json!({
            "name": "upsert_weekly_focus",
            "description": "新增或更新一条周重点（weekStart 会自动归一化至该周周一）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "可选，更新已有周重点时传入" },
                    "weekStart": { "type": "string", "description": "周内任意日期 YYYY-MM-DD" },
                    "title": { "type": "string", "description": "周重点标题" },
                    "targetText": { "type": "string", "description": "可选目标节点说明，如 周五前" },
                    "statusNote": { "type": "string", "description": "可选进展备注" },
                    "isDone": { "type": "boolean", "description": "是否完成，默认 false" }
                },
                "required": ["weekStart", "title"]
            }
        }),
        json!({
            "name": "upsert_daily_task",
            "description": "新增或更新一条日待办；默认开启防冲突校验（allowOverlap=false），冲突时返回冲突列表与当日 freeSlots。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "可选，更新已有待办时传入（冲突检测自动排除自身）" },
                    "taskDate": { "type": "string", "description": "日期 YYYY-MM-DD" },
                    "startTime": { "type": "string", "description": "开始时间 HH:MM（如 09:30）" },
                    "endTime": { "type": "string", "description": "结束时间 HH:MM（必须晚于开始时间）" },
                    "title": { "type": "string", "description": "任务标题" },
                    "isDone": { "type": "boolean", "description": "是否完成，默认 false" },
                    "allowOverlap": { "type": "boolean", "description": "是否允许与未完成待办时段重叠，默认 false" }
                },
                "required": ["taskDate", "startTime", "endTime", "title"]
            }
        }),
        json!({
            "name": "move_daily_task",
            "description": "将已有日待办跨天改期至 targetDate，默认开启防冲突校验并自动重算目标日排序。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "日待办 ID" },
                    "targetDate": { "type": "string", "description": "目标日期 YYYY-MM-DD" },
                    "allowOverlap": { "type": "boolean", "description": "是否允许与目标日未完成待办冲突，默认 false" }
                },
                "required": ["id", "targetDate"]
            }
        }),
        json!({
            "name": "upsert_daily_memo",
            "description": "新增或更新一条日备忘；未传 reminderTime 时会自动从正文末尾提取并剥离 @HH:MM / @9点半 提醒时间。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "可选，更新已有备忘时传入" },
                    "memoDate": { "type": "string", "description": "日期 YYYY-MM-DD" },
                    "content": { "type": "string", "description": "备忘正文" },
                    "reminderTime": { "type": "string", "description": "可选提醒时间 HH:MM" }
                },
                "required": ["memoDate", "content"]
            }
        }),
        json!({
            "name": "upsert_persistent_goal",
            "description": "新增或更新一条跨周目标（支持量化步数 currentStep/totalSteps 与备注）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "可选，更新已有跨周目标时传入" },
                    "title": { "type": "string", "description": "目标标题" },
                    "currentStep": { "type": "integer", "description": "当前步数（需与 totalSteps 同传）" },
                    "totalSteps": { "type": "integer", "description": "总步数（>= 1）" },
                    "targetText": { "type": "string", "description": "可选预期节点，如 月底前" },
                    "note": { "type": "string", "description": "可选备注" },
                    "status": {
                        "type": "string",
                        "enum": ["active", "paused", "done", "dropped"],
                        "description": "目标状态，默认 active"
                    }
                },
                "required": ["title"]
            }
        }),
        json!({
            "name": "transition_goal_status",
            "description": "流转跨周目标生命周期状态（active / paused / done / dropped），自动维护 closedAt。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "跨周目标 ID" },
                    "status": {
                        "type": "string",
                        "enum": ["active", "paused", "done", "dropped"],
                        "description": "目标新状态"
                    }
                },
                "required": ["id", "status"]
            }
        }),
        json!({
            "name": "toggle_item_done",
            "description": "快速切换周重点（focus）或日待办（task）的完成状态。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entityType": { "type": "string", "enum": ["focus", "task"] },
                    "id": { "type": "string", "description": "记录 ID" },
                    "isDone": { "type": "boolean", "description": "目标完成状态" }
                },
                "required": ["entityType", "id", "isDone"]
            }
        }),
        json!({
            "name": "delete_item",
            "description": "删除单条记录（focus / task / memo / goal），先校验 ID 存在再写入跨端同步墓碑。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entityType": { "type": "string", "enum": ["focus", "task", "memo", "goal"] },
                    "id": { "type": "string", "description": "记录 ID" }
                },
                "required": ["entityType", "id"]
            }
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    fn temp_mcp_server(name: &str) -> (McpServer, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "local_schedule_mcp_test_{}_{}",
            name,
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        let server = McpServer::new(Some(dir.to_string_lossy().to_string()));
        (server, dir)
    }

    fn call_tool(server: &McpServer, name: &str, args: Value) -> (bool, Value) {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": args
            }
        });
        let resp = server.handle_message(&req).expect("response");
        let result = resp.get("result").expect("result");
        let is_err = result.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
        let text = result["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        (is_err, parsed)
    }

    #[test]
    fn concurrent_move_and_create_cannot_double_book() {
        let (server, dir) = temp_mcp_server("concurrent");
        let task = json!({"taskDate":"2026-12-16","startTime":"10:00","endTime":"11:00","title":"A"});
        let (err, original) = call_tool(&server, "upsert_daily_task", task.clone());
        assert!(!err);
        let barrier = std::sync::Barrier::new(2);
        let mut create = task;
        create["taskDate"] = json!("2026-12-17");
        let change = json!({"id":original["id"],"targetDate":"2026-12-17"});
        let (a, b) = std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                barrier.wait();
                call_tool(&server, "upsert_daily_task", create.clone())
            });
            barrier.wait();
            let moved = call_tool(&server, "move_daily_task", change);
            (worker.join().unwrap(), moved)
        });
        assert_ne!(a.0, b.0);
        let rejected = if a.0 { a.1 } else { b.1 };
        assert_eq!(rejected["conflicts"].as_array().unwrap().len(), 1);
        let store = DataStore::open_at_dir(dir.clone()).unwrap();
        assert_eq!(store.get_day("2026-12-17").unwrap().tasks.len(), 1);
        assert_eq!(store.get_local_change_seq().unwrap(), 2);
        drop(store);
        create["allowOverlap"] = json!(true);
        assert!(!call_tool(&server, "upsert_daily_task", create).0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_initialize_negotiation_and_tools_list() {
        let (server, dir) = temp_mcp_server("init");

        let resp_2025 = server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": { "protocolVersion": "2025-03-26" }
            }))
            .unwrap();
        assert_eq!(resp_2025["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(resp_2025["result"]["serverInfo"]["name"], "local-schedule-mcp");

        let resp_fallback = server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "initialize",
                "params": { "protocolVersion": "2099-01-01" }
            }))
            .unwrap();
        assert_eq!(resp_fallback["result"]["protocolVersion"], "2024-11-05");

        // Notification produces no response
        assert!(server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .is_none());

        let tools_resp = server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/list"
            }))
            .unwrap();
        assert_eq!(tools_resp["result"]["tools"].as_array().unwrap().len(), 12);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_full_mcp_tool_roundtrip_conflict_memo_strip_and_delete_guard() {
        let (server, dir) = temp_mcp_server("roundtrip");

        // 1. Create task
        let (err, t1) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "taskDate": "2026-12-16",
                "startTime": "10:00",
                "endTime": "11:00",
                "title": "架构评审"
            }),
        );
        assert!(!err);
        let t1_id = t1["id"].as_str().unwrap().to_string();

        // 2. Overlapping task rejected by default with conflicts & freeSlots
        let (err, conflict_body) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "taskDate": "2026-12-16",
                "startTime": "10:30",
                "endTime": "11:30",
                "title": "冲突会议"
            }),
        );
        assert!(err);
        assert_eq!(conflict_body["conflicts"].as_array().unwrap().len(), 1);
        assert!(!conflict_body["freeSlots"].as_array().unwrap().is_empty());

        // 3. Editing self must NOT conflict with self
        let (err, t1_edited) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "id": t1_id,
                "taskDate": "2026-12-16",
                "startTime": "10:15",
                "endTime": "11:15",
                "title": "架构评审（顺延15分）"
            }),
        );
        assert!(!err);
        assert_eq!(t1_edited["startTime"], "10:15");

        // 4. Memo trailing @time extracted and stripped from content
        let (err, memo) = call_tool(
            &server,
            "upsert_daily_memo",
            json!({
                "memoDate": "2026-12-16",
                "content": "发版前核对文案 @15:30"
            }),
        );
        assert!(!err);
        assert_eq!(memo["content"], "发版前核对文案");
        assert_eq!(memo["reminderTime"], "15:30");

        // 5. Persistent goal create + status transition
        let (err, goal) = call_tool(
            &server,
            "upsert_persistent_goal",
            json!({
                "title": "完成 0.8.0 MCP",
                "currentStep": 1,
                "totalSteps": 3
            }),
        );
        assert!(!err);
        let goal_id = goal["id"].as_str().unwrap().to_string();

        let (err, paused) = call_tool(
            &server,
            "transition_goal_status",
            json!({
                "id": goal_id,
                "status": "paused"
            }),
        );
        assert!(!err);
        assert_eq!(paused["status"], "paused");

        // 6. Move task to next day
        let (err, moved) = call_tool(
            &server,
            "move_daily_task",
            json!({
                "id": t1_id,
                "targetDate": "2026-12-17"
            }),
        );
        assert!(!err);
        assert_eq!(moved["taskDate"], "2026-12-17");

        // 7. Delete non-existent ID fails and does NOT write tombstone
        let (err, _) = call_tool(
            &server,
            "delete_item",
            json!({
                "entityType": "task",
                "id": "ghost-id-999"
            }),
        );
        assert!(err);
        let store = DataStore::open_at_dir(dir.clone()).unwrap();
        let (snap, _) = store.export_sync_snapshot("Test").unwrap();
        assert!(snap.tombstones.is_empty());
        drop(store);

        // 8. Delete real ID succeeds and records tombstone
        let (err, del_res) = call_tool(
            &server,
            "delete_item",
            json!({
                "entityType": "task",
                "id": t1_id
            }),
        );
        assert!(!err);
        assert_eq!(del_res["deleted"], true);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn test_partial_update_preserves_omitted_fields() {
        let (server, dir) = temp_mcp_server("partial_update");

        // Persistent goal: create with steps/note/targetText, pause it, then update title only
        let (err, goal) = call_tool(
            &server,
            "upsert_persistent_goal",
            json!({
                "title": "初始目标",
                "currentStep": 2,
                "totalSteps": 5,
                "targetText": "月底前",
                "note": "关键备注",
                "status": "paused"
            }),
        );
        assert!(!err);
        let goal_id = goal["id"].as_str().unwrap().to_string();

        let (err, goal_updated) = call_tool(
            &server,
            "upsert_persistent_goal",
            json!({
                "id": goal_id,
                "title": "更新后目标"
            }),
        );
        assert!(!err);
        assert_eq!(goal_updated["title"], "更新后目标");
        assert_eq!(goal_updated["currentStep"], 2);
        assert_eq!(goal_updated["totalSteps"], 5);
        assert_eq!(goal_updated["targetText"], "月底前");
        assert_eq!(goal_updated["note"], "关键备注");
        assert_eq!(goal_updated["status"], "paused");

        // Weekly focus: create done focus with targetText/statusNote, update title only
        let (err, focus) = call_tool(
            &server,
            "upsert_weekly_focus",
            json!({
                "weekStart": "2026-12-16",
                "title": "周重点 A",
                "targetText": "周五前",
                "statusNote": "已完成初稿",
                "isDone": true
            }),
        );
        assert!(!err);
        let focus_id = focus["id"].as_str().unwrap().to_string();

        let (err, focus_updated) = call_tool(
            &server,
            "upsert_weekly_focus",
            json!({
                "id": focus_id,
                "weekStart": "2026-12-16",
                "title": "周重点 A（修订）"
            }),
        );
        assert!(!err);
        assert_eq!(focus_updated["targetText"], "周五前");
        assert_eq!(focus_updated["statusNote"], "已完成初稿");
        assert_eq!(focus_updated["isDone"], true);

        // Daily task: completed task keeps isDone=true when omitted
        let (err, task) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "taskDate": "2026-12-16",
                "startTime": "09:00",
                "endTime": "10:00",
                "title": "早会",
                "isDone": true
            }),
        );
        assert!(!err);
        let task_id = task["id"].as_str().unwrap().to_string();

        let (err, task_updated) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "id": task_id,
                "taskDate": "2026-12-16",
                "startTime": "09:00",
                "endTime": "10:00",
                "title": "早会（纪要已发）"
            }),
        );
        assert!(!err);
        assert_eq!(task_updated["isDone"], true);

        // Daily memo: keeps reminderTime when omitted, clears when explicitly passed empty
        let (err, memo) = call_tool(
            &server,
            "upsert_daily_memo",
            json!({
                "memoDate": "2026-12-16",
                "content": "记得开会 @14:30"
            }),
        );
        assert!(!err);
        let memo_id = memo["id"].as_str().unwrap().to_string();
        assert_eq!(memo["reminderTime"], "14:30");

        let (err, memo_updated) = call_tool(
            &server,
            "upsert_daily_memo",
            json!({
                "id": memo_id,
                "memoDate": "2026-12-16",
                "content": "记得带电脑开会"
            }),
        );
        assert!(!err);
        assert_eq!(memo_updated["reminderTime"], "14:30");

        let (err, memo_cleared) = call_tool(
            &server,
            "upsert_daily_memo",
            json!({
                "id": memo_id,
                "memoDate": "2026-12-16",
                "content": "记得带电脑开会",
                "reminderTime": ""
            }),
        );
        assert!(!err);
        assert!(memo_cleared["reminderTime"].is_null());

        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn test_readonly_mcp_tools_succeed_on_readonly_db_and_dir() {
        use std::os::unix::fs::PermissionsExt;

        let (server, dir) = temp_mcp_server("readonly_mcp");

        // Seed sample schedule records while writable
        let (err, _) = call_tool(
            &server,
            "upsert_weekly_focus",
            json!({
                "weekStart": "2026-12-16",
                "title": "只读复测重点",
                "targetText": "周五前"
            }),
        );
        assert!(!err);

        let (err, _) = call_tool(
            &server,
            "upsert_daily_task",
            json!({
                "taskDate": "2026-12-16",
                "startTime": "14:00",
                "endTime": "15:00",
                "title": "只读评审会议"
            }),
        );
        assert!(!err);

        let (err, _) = call_tool(
            &server,
            "upsert_daily_memo",
            json!({
                "memoDate": "2026-12-16",
                "content": "提交截止材料 @16:00"
            }),
        );
        assert!(!err);

        let (err, _) = call_tool(
            &server,
            "upsert_persistent_goal",
            json!({
                "title": "长期只读巡检目标"
            }),
        );
        assert!(!err);

        // Remove exports/ and lock both database files and parent directory to read-only
        let _ = fs::remove_dir_all(dir.join("exports"));
        for fname in ["data.sqlite", "data.sqlite-wal", "data.sqlite-shm"] {
            let p = dir.join(fname);
            if p.exists() {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o444)).unwrap();
            }
        }
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();

        // All 4 read-only tools must succeed without writing settings or creating directories
        let (err, range) = call_tool(
            &server,
            "get_schedule_range",
            json!({
                "startDate": "2026-12-16",
                "endDate": "2026-12-16",
                "includeActiveGoals": true
            }),
        );
        assert!(!err, "get_schedule_range failed on readonly db: {}", range);
        assert_eq!(range["dailyTasks"].as_array().unwrap().len(), 1);
        assert_eq!(range["dailyMemos"].as_array().unwrap().len(), 1);
        assert_eq!(range["weeklyFocus"].as_array().unwrap().len(), 1);
        assert_eq!(range["activeGoals"].as_array().unwrap().len(), 1);

        let (err, search) = call_tool(
            &server,
            "search_schedule",
            json!({ "query": "只读" }),
        );
        assert!(!err, "search_schedule failed on readonly db: {}", search);
        assert!(search["totalMatches"].as_u64().unwrap() >= 3);

        let (err, unfinished) = call_tool(
            &server,
            "get_unfinished_items",
            json!({ "beforeDate": "2026-12-17", "daysBack": 7 }),
        );
        assert!(!err, "get_unfinished_items failed on readonly db: {}", unfinished);
        assert_eq!(unfinished["dailyTasks"].as_array().unwrap().len(), 1);
        assert_eq!(unfinished["weeklyFocus"].as_array().unwrap().len(), 1);
        assert_eq!(unfinished["persistentGoals"].as_array().unwrap().len(), 1);

        let (err, goals) = call_tool(&server, "list_persistent_goals", json!({}));
        assert!(!err, "list_persistent_goals failed on readonly db: {}", goals);
        assert_eq!(goals["count"], 1);

        // Unknown tool returns JSON-RPC -32602 without touching SQLite
        let unknown_resp = server
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 99,
                "method": "tools/call",
                "params": { "name": "nonexistent_tool", "arguments": {} }
            }))
            .unwrap();
        assert_eq!(unknown_resp["error"]["code"], -32602);

        // Restore permissions before cleanup
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        for fname in ["data.sqlite", "data.sqlite-wal", "data.sqlite-shm"] {
            let p = dir.join(fname);
            if p.exists() {
                fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
            }
        }
        let _ = fs::remove_dir_all(dir);
    }
}
