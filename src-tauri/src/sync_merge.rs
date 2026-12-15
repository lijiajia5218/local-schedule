use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Duration, Utc};

use crate::core_schedule::{
    DailyMemo, DailyTask, PersistentGoal, SyncSnapshotV1, SyncTombstone, SyncedSettings,
    WeeklyFocus,
};

const TOMBSTONE_TTL_DAYS: i64 = 90;

#[derive(Debug, Clone)]
pub struct MergeOutput {
    pub snapshot: SyncSnapshotV1,
    pub applied_remote_count: usize,
    pub need_push: bool,
    pub changed_memo_ids: Vec<String>,
}

/// Parses an RFC3339 timestamp into `DateTime<Utc>`. Falls back to UNIX epoch if invalid.
pub fn parse_rfc3339_utc(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
}

fn tie_break_pick<T: serde::Serialize>(a: &T, b: &T) -> bool {
    let sa = serde_json::to_string(a).unwrap_or_default();
    let sb = serde_json::to_string(b).unwrap_or_default();
    sa >= sb
}

enum EntityOutcome<T> {
    Alive {
        item: T,
        changed_locally: bool,
    },
    Deleted {
        tombstone: SyncTombstone,
        changed_locally: bool,
    },
}

fn merge_record_maps<T>(
    entity_type: &str,
    local_items: &[T],
    remote_items: &[T],
    local_tombstones: &BTreeMap<String, SyncTombstone>,
    remote_tombstones: &BTreeMap<String, SyncTombstone>,
    now_utc: DateTime<Utc>,
    id_fn: impl Fn(&T) -> &str,
    updated_fn: impl Fn(&T) -> &str,
    diff_from_local_fn: impl Fn(&T, &T) -> bool,
) -> (Vec<T>, Vec<SyncTombstone>, usize, Vec<String>)
where
    T: Clone + PartialEq + serde::Serialize,
{
    let local_map: BTreeMap<String, &T> = local_items
        .iter()
        .map(|item| (id_fn(item).to_string(), item))
        .collect();
    let remote_map: BTreeMap<String, &T> = remote_items
        .iter()
        .map(|item| (id_fn(item).to_string(), item))
        .collect();

    let mut all_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for id in local_map
        .keys()
        .chain(remote_map.keys())
        .chain(local_tombstones.keys())
        .chain(remote_tombstones.keys())
    {
        if seen.insert(id.clone()) {
            all_ids.push(id.clone());
        }
    }
    all_ids.sort();

    let expiry_cutoff = now_utc - Duration::days(TOMBSTONE_TTL_DAYS);
    let mut merged_items = Vec::new();
    let mut merged_tombstones = Vec::new();
    let mut applied_remote_count = 0usize;
    let mut changed_ids = Vec::new();

    for id in all_ids {
        let local_item = local_map.get(&id).copied();
        let remote_item = remote_map.get(&id).copied();
        let local_tomb = local_tombstones.get(&id);
        let remote_tomb = remote_tombstones.get(&id);

        let outcome: Option<EntityOutcome<T>> = match (local_item, remote_item, local_tomb, remote_tomb) {
            // Both sides have live records -> LWW by updated_at, deterministic tie-breaker
            (Some(l), Some(r), _, _) => {
                let l_ts = parse_rfc3339_utc(updated_fn(l));
                let r_ts = parse_rfc3339_utc(updated_fn(r));
                let pick_local = if l_ts > r_ts {
                    true
                } else if r_ts > l_ts {
                    false
                } else {
                    tie_break_pick(l, r)
                };
                if pick_local {
                    Some(EntityOutcome::Alive {
                        item: l.clone(),
                        changed_locally: false,
                    })
                } else {
                    let changed = diff_from_local_fn(l, r);
                    Some(EntityOutcome::Alive {
                        item: r.clone(),
                        changed_locally: changed,
                    })
                }
            }
            // Local live, remote missing: either Case 4 (remote tombstone) or Case 1 (local new)
            (Some(l), None, _, Some(tr)) => {
                let l_ts = parse_rfc3339_utc(updated_fn(l));
                let tr_ts = parse_rfc3339_utc(&tr.deleted_at);
                if tr_ts >= l_ts {
                    Some(EntityOutcome::Deleted {
                        tombstone: tr.clone(),
                        changed_locally: true,
                    })
                } else {
                    Some(EntityOutcome::Alive {
                        item: l.clone(),
                        changed_locally: false,
                    })
                }
            }
            (Some(l), None, _, None) => Some(EntityOutcome::Alive {
                item: l.clone(),
                changed_locally: false,
            }),
            // Remote live, local missing: either Case 5 (local tombstone) or Case 2 (remote new)
            (None, Some(r), Some(tl), _) => {
                let r_ts = parse_rfc3339_utc(updated_fn(r));
                let tl_ts = parse_rfc3339_utc(&tl.deleted_at);
                if tl_ts >= r_ts {
                    Some(EntityOutcome::Deleted {
                        tombstone: tl.clone(),
                        changed_locally: false,
                    })
                } else {
                    Some(EntityOutcome::Alive {
                        item: r.clone(),
                        changed_locally: true,
                    })
                }
            }
            (None, Some(r), None, _) => Some(EntityOutcome::Alive {
                item: r.clone(),
                changed_locally: true,
            }),
            // Case 6: tombstones only
            (None, None, Some(tl), Some(tr)) => {
                let tl_ts = parse_rfc3339_utc(&tl.deleted_at);
                let tr_ts = parse_rfc3339_utc(&tr.deleted_at);
                let winner = if tr_ts > tl_ts {
                    tr.clone()
                } else if tl_ts > tr_ts {
                    tl.clone()
                } else if tl.deleted_at >= tr.deleted_at {
                    tl.clone()
                } else {
                    tr.clone()
                };
                Some(EntityOutcome::Deleted {
                    tombstone: winner,
                    changed_locally: false,
                })
            }
            (None, None, Some(tl), None) => Some(EntityOutcome::Deleted {
                tombstone: tl.clone(),
                changed_locally: false,
            }),
            (None, None, None, Some(tr)) => Some(EntityOutcome::Deleted {
                tombstone: tr.clone(),
                changed_locally: false,
            }),
            (None, None, None, None) => None,
        };

        if let Some(outcome) = outcome {
            match outcome {
                EntityOutcome::Alive {
                    item,
                    changed_locally,
                } => {
                    if changed_locally {
                        applied_remote_count += 1;
                        changed_ids.push(id);
                    }
                    merged_items.push(item);
                }
                EntityOutcome::Deleted {
                    mut tombstone,
                    changed_locally,
                } => {
                    tombstone.entity_type = entity_type.to_string();
                    tombstone.entity_id = id.clone();
                    if changed_locally {
                        applied_remote_count += 1;
                        changed_ids.push(id);
                    }
                    if parse_rfc3339_utc(&tombstone.deleted_at) >= expiry_cutoff {
                        merged_tombstones.push(tombstone);
                    }
                }
            }
        }
    }

    (merged_items, merged_tombstones, applied_remote_count, changed_ids)
}

fn split_tombstones(
    tombstones: &[SyncTombstone],
) -> (
    BTreeMap<String, SyncTombstone>,
    BTreeMap<String, SyncTombstone>,
    BTreeMap<String, SyncTombstone>,
    BTreeMap<String, SyncTombstone>,
) {
    let mut focus: BTreeMap<String, SyncTombstone> = BTreeMap::new();
    let mut task: BTreeMap<String, SyncTombstone> = BTreeMap::new();
    let mut memo: BTreeMap<String, SyncTombstone> = BTreeMap::new();
    let mut goal: BTreeMap<String, SyncTombstone> = BTreeMap::new();

    for t in tombstones {
        let target = match t.entity_type.as_str() {
            "focus" => Some(&mut focus),
            "task" => Some(&mut task),
            "memo" => Some(&mut memo),
            "goal" => Some(&mut goal),
            _ => None,
        };
        if let Some(map) = target {
            let replace = match map.get(&t.entity_id) {
                Some(existing) => {
                    parse_rfc3339_utc(&t.deleted_at) > parse_rfc3339_utc(&existing.deleted_at)
                }
                None => true,
            };
            if replace {
                map.insert(t.entity_id.clone(), t.clone());
            }
        }
    }

    (focus, task, memo, goal)
}

fn merge_settings(
    local: Option<&SyncedSettings>,
    remote: Option<&SyncedSettings>,
) -> (Option<SyncedSettings>, bool) {
    match (local, remote) {
        (None, None) => (None, false),
        (Some(l), None) => (Some(l.clone()), false),
        (None, Some(r)) => (Some(r.clone()), true),
        (Some(l), Some(r)) => {
            let l_ts = l
                .reminder_lead_updated_at
                .as_deref()
                .map(parse_rfc3339_utc)
                .unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
            let r_ts = r
                .reminder_lead_updated_at
                .as_deref()
                .map(parse_rfc3339_utc)
                .unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
            if r_ts > l_ts {
                (Some(r.clone()), r.reminder_lead_minutes != l.reminder_lead_minutes)
            } else if l_ts > r_ts {
                (Some(l.clone()), false)
            } else if tie_break_pick(l, r) {
                (Some(l.clone()), false)
            } else {
                (Some(r.clone()), r.reminder_lead_minutes != l.reminder_lead_minutes)
            }
        }
    }
}

fn canonical_tombstones(list: &[SyncTombstone]) -> Vec<SyncTombstone> {
    let mut v = list.to_vec();
    v.sort_by(|a, b| {
        a.entity_type
            .cmp(&b.entity_type)
            .then_with(|| a.entity_id.cmp(&b.entity_id))
            .then_with(|| a.deleted_at.cmp(&b.deleted_at))
    });
    v
}

/// Deterministically merges `local` and `remote` snapshots using UTC LWW + Tombstones.
pub fn merge_snapshots(
    local: &SyncSnapshotV1,
    remote: &SyncSnapshotV1,
    now_utc: DateTime<Utc>,
) -> MergeOutput {
    let (local_ft, local_tt, local_mt, local_gt) = split_tombstones(&local.tombstones);
    let (remote_ft, remote_tt, remote_mt, remote_gt) = split_tombstones(&remote.tombstones);

    let (mut weekly_focus, mut ft_out, f_applied, _) = merge_record_maps(
        "focus",
        &local.weekly_focus,
        &remote.weekly_focus,
        &local_ft,
        &remote_ft,
        now_utc,
        |f: &WeeklyFocus| f.id.as_str(),
        |f: &WeeklyFocus| f.updated_at.as_str(),
        |l, r| l != r,
    );
    weekly_focus.sort_by(|a, b| {
        a.week_start
            .cmp(&b.week_start)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });

    let (mut daily_task, mut tt_out, t_applied, _) = merge_record_maps(
        "task",
        &local.daily_task,
        &remote.daily_task,
        &local_tt,
        &remote_tt,
        now_utc,
        |t: &DailyTask| t.id.as_str(),
        |t: &DailyTask| t.updated_at.as_str(),
        |l, r| l != r,
    );
    daily_task.sort_by(|a, b| {
        a.task_date
            .cmp(&b.task_date)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.start_time.cmp(&b.start_time))
            .then_with(|| a.id.cmp(&b.id))
    });

    let (mut daily_memo, mut mt_out, m_applied, changed_memo_ids) = merge_record_maps(
        "memo",
        &local.daily_memo,
        &remote.daily_memo,
        &local_mt,
        &remote_mt,
        now_utc,
        |m: &DailyMemo| m.id.as_str(),
        |m: &DailyMemo| m.updated_at.as_str(),
        |l, r| l != r,
    );
    daily_memo.sort_by(|a, b| {
        a.memo_date
            .cmp(&b.memo_date)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });

    let (mut persistent_goals, mut gt_out, g_applied, _) = merge_record_maps(
        "goal",
        &local.persistent_goals,
        &remote.persistent_goals,
        &local_gt,
        &remote_gt,
        now_utc,
        |g: &PersistentGoal| g.id.as_str(),
        |g: &PersistentGoal| g.updated_at.as_str(),
        |l, r| l != r,
    );
    persistent_goals.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut tombstones = Vec::new();
    tombstones.append(&mut ft_out);
    tombstones.append(&mut tt_out);
    tombstones.append(&mut mt_out);
    tombstones.append(&mut gt_out);
    tombstones = canonical_tombstones(&tombstones);

    let (synced_settings, settings_applied) = merge_settings(
        local.synced_settings.as_ref(),
        remote.synced_settings.as_ref(),
    );

    let applied_remote_count =
        f_applied + t_applied + m_applied + g_applied + usize::from(settings_applied);

    // Check if merged content differs from remote content so we know whether to push
    let mut remote_focus_sorted = remote.weekly_focus.clone();
    remote_focus_sorted.sort_by(|a, b| {
        a.week_start
            .cmp(&b.week_start)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut remote_task_sorted = remote.daily_task.clone();
    remote_task_sorted.sort_by(|a, b| {
        a.task_date
            .cmp(&b.task_date)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.start_time.cmp(&b.start_time))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut remote_memo_sorted = remote.daily_memo.clone();
    remote_memo_sorted.sort_by(|a, b| {
        a.memo_date
            .cmp(&b.memo_date)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut remote_goal_sorted = remote.persistent_goals.clone();
    remote_goal_sorted.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| a.id.cmp(&b.id))
    });

    let need_push = weekly_focus != remote_focus_sorted
        || daily_task != remote_task_sorted
        || daily_memo != remote_memo_sorted
        || persistent_goals != remote_goal_sorted
        || tombstones != canonical_tombstones(&remote.tombstones)
        || synced_settings != remote.synced_settings;

    let next_revision = remote.revision.max(local.revision) + if need_push { 1 } else { 0 };

    let snapshot = SyncSnapshotV1 {
        format_version: 1,
        schema_version: 5,
        revision: next_revision,
        exported_at: now_utc.to_rfc3339(),
        device_id: local.device_id.clone(),
        device_name: local.device_name.clone(),
        weekly_focus,
        daily_task,
        daily_memo,
        persistent_goals,
        tombstones,
        synced_settings,
    };

    MergeOutput {
        snapshot,
        applied_remote_count,
        need_push,
        changed_memo_ids,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_snapshot(device_id: &str, revision: i64) -> SyncSnapshotV1 {
        SyncSnapshotV1 {
            format_version: 1,
            schema_version: 5,
            revision,
            exported_at: "2026-12-01T00:00:00Z".to_string(),
            device_id: device_id.to_string(),
            device_name: "Test".to_string(),
            weekly_focus: vec![],
            daily_task: vec![],
            daily_memo: vec![],
            persistent_goals: vec![],
            tombstones: vec![],
            synced_settings: None,
        }
    }

    fn make_task(id: &str, title: &str, updated_at: &str) -> DailyTask {
        DailyTask {
            id: id.to_string(),
            task_date: "2026-12-01".to_string(),
            start_time: "09:00".to_string(),
            end_time: "10:00".to_string(),
            title: title.to_string(),
            is_done: false,
            sort_order: 0,
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: updated_at.to_string(),
        }
    }

    fn make_memo(id: &str, content: &str, reminder: Option<&str>, updated_at: &str) -> DailyMemo {
        DailyMemo {
            id: id.to_string(),
            memo_date: "2026-12-01".to_string(),
            content: content.to_string(),
            reminder_time: reminder.map(|s| s.to_string()),
            sort_order: 0,
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: updated_at.to_string(),
        }
    }

    #[test]
    fn test_merge_truth_table_six_cases() {
        let now = parse_rfc3339_utc("2026-12-02T00:00:00Z");
        let mut local = empty_snapshot("dev-a", 1);
        let mut remote = empty_snapshot("dev-b", 2);

        // Case 1: local new
        local
            .daily_task
            .push(make_task("c1", "Local New", "2026-12-01T10:00:00Z"));
        // Case 2: remote new
        remote
            .daily_task
            .push(make_task("c2", "Remote New", "2026-12-01T10:00:00Z"));
        // Case 3: both exist -> later wins
        local
            .daily_task
            .push(make_task("c3", "Local Older", "2026-12-01T09:00:00Z"));
        remote
            .daily_task
            .push(make_task("c3", "Remote Newer", "2026-12-01T11:00:00Z"));
        // Case 4a: local live, remote tombstone newer -> deleted
        local
            .daily_task
            .push(make_task("c4a", "Del Target", "2026-12-01T08:00:00Z"));
        remote.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c4a".to_string(),
            deleted_at: "2026-12-01T09:00:00Z".to_string(),
        });
        // Case 4b: local edited after remote tombstone -> resurrected
        local
            .daily_task
            .push(make_task("c4b", "Rebuilt", "2026-12-01T12:00:00Z"));
        remote.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c4b".to_string(),
            deleted_at: "2026-12-01T09:00:00Z".to_string(),
        });
        // Case 5a: local tombstone newer than remote live -> suppressed
        local.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c5a".to_string(),
            deleted_at: "2026-12-01T10:00:00Z".to_string(),
        });
        remote
            .daily_task
            .push(make_task("c5a", "Stale Remote", "2026-12-01T09:00:00Z"));
        // Case 5b: remote edited after local tombstone -> adopted
        local.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c5b".to_string(),
            deleted_at: "2026-12-01T08:00:00Z".to_string(),
        });
        remote
            .daily_task
            .push(make_task("c5b", "Updated After Del", "2026-12-01T12:00:00Z"));
        // Case 6: both tombstones -> latest deleted_at
        local.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c6".to_string(),
            deleted_at: "2026-12-01T07:00:00Z".to_string(),
        });
        remote.tombstones.push(SyncTombstone {
            entity_type: "task".to_string(),
            entity_id: "c6".to_string(),
            deleted_at: "2026-12-01T08:00:00Z".to_string(),
        });

        let out = merge_snapshots(&local, &remote, now);
        let ids: Vec<&str> = out.snapshot.daily_task.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["c1", "c2", "c3", "c4b", "c5b"]);
        assert_eq!(
            out.snapshot
                .daily_task
                .iter()
                .find(|t| t.id == "c3")
                .unwrap()
                .title,
            "Remote Newer"
        );
        assert_eq!(out.applied_remote_count, 4); // c2, c3, c4a, c5b
        assert!(out.need_push);

        let tomb_map: BTreeMap<&str, &str> = out
            .snapshot
            .tombstones
            .iter()
            .map(|t| (t.entity_id.as_str(), t.deleted_at.as_str()))
            .collect();
        assert_eq!(tomb_map.get("c4a"), Some(&"2026-12-01T09:00:00Z"));
        assert_eq!(tomb_map.get("c5a"), Some(&"2026-12-01T10:00:00Z"));
        assert_eq!(tomb_map.get("c6"), Some(&"2026-12-01T08:00:00Z"));
        assert!(!tomb_map.contains_key("c4b"));
        assert!(!tomb_map.contains_key("c5b"));
    }

    #[test]
    fn test_commutativity_idempotence_tiebreaker_and_utc_formats() {
        let now = parse_rfc3339_utc("2026-12-02T00:00:00Z");
        let mut a = empty_snapshot("dev-a", 1);
        let mut b = empty_snapshot("dev-b", 1);

        // Same timestamp, different content -> deterministic tie-breaker
        a.daily_task
            .push(make_task("t1", "Alpha", "2026-12-01T10:00:00+00:00"));
        b.daily_task
            .push(make_task("t1", "Zeta", "2026-12-01T10:00:00Z"));

        // Different UTC fractional representations: .5Z > .123Z!
        a.daily_memo.push(make_memo(
            "m1",
            "Half second",
            Some("09:00"),
            "2026-12-01T10:00:00.5Z",
        ));
        b.daily_memo.push(make_memo(
            "m1",
            "Earlier ms",
            Some("10:00"),
            "2026-12-01T10:00:00.123Z",
        ));

        a.synced_settings = Some(SyncedSettings {
            reminder_lead_minutes: 10,
            reminder_lead_updated_at: Some("2026-12-01T08:00:00Z".to_string()),
        });
        b.synced_settings = Some(SyncedSettings {
            reminder_lead_minutes: 15,
            reminder_lead_updated_at: Some("2026-12-01T09:00:00Z".to_string()),
        });

        let ab = merge_snapshots(&a, &b, now);
        let ba = merge_snapshots(&b, &a, now);

        assert_eq!(ab.snapshot.weekly_focus, ba.snapshot.weekly_focus);
        assert_eq!(ab.snapshot.daily_task, ba.snapshot.daily_task);
        assert_eq!(ab.snapshot.daily_memo, ba.snapshot.daily_memo);
        assert_eq!(ab.snapshot.tombstones, ba.snapshot.tombstones);
        assert_eq!(ab.snapshot.synced_settings, ba.snapshot.synced_settings);

        assert_eq!(ab.snapshot.daily_memo[0].content, "Half second");
        assert_eq!(ab.snapshot.synced_settings.as_ref().unwrap().reminder_lead_minutes, 15);

        // Idempotence: merge(X, X) == X
        let aa = merge_snapshots(&ab.snapshot, &ab.snapshot, now);
        assert_eq!(aa.applied_remote_count, 0);
        assert!(!aa.need_push);
        assert_eq!(aa.snapshot.daily_task, ab.snapshot.daily_task);
        assert_eq!(aa.snapshot.daily_memo, ab.snapshot.daily_memo);
    }

    #[test]
    fn test_tombstone_90_day_expiry() {
        let now = parse_rfc3339_utc("2026-12-02T00:00:00Z");
        let mut local = empty_snapshot("dev-a", 1);
        let remote = empty_snapshot("dev-b", 1);

        local.tombstones.push(SyncTombstone {
            entity_type: "focus".to_string(),
            entity_id: "expired".to_string(),
            deleted_at: "2026-08-01T00:00:00Z".to_string(), // > 90 days old
        });
        local.tombstones.push(SyncTombstone {
            entity_type: "focus".to_string(),
            entity_id: "fresh".to_string(),
            deleted_at: "2026-11-20T00:00:00Z".to_string(),
        });

        let out = merge_snapshots(&local, &remote, now);
        assert_eq!(out.snapshot.tombstones.len(), 1);
        assert_eq!(out.snapshot.tombstones[0].entity_id, "fresh");
    }
}
