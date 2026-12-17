use super::*;
use std::future::Future;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Resolution {
    Probe,
    Repair,
}

// Read every copy before allowing any write. The first-login probe is read-only.
pub(super) async fn resolve_duplicates<D, M, U, R>(
    mut files: Vec<DriveFileMeta>,
    mode: Resolution,
    download: impl Fn(String) -> D,
    metadata: impl Fn(String) -> M,
    upload: impl Fn(SyncSnapshotV1) -> U,
    delete: impl Fn(String) -> R,
) -> Result<(DriveFileMeta, SyncSnapshotV1), DriveError>
where
    D: Future<Output = Result<SyncSnapshotV1, DriveError>>,
    M: Future<Output = Result<DriveFileMeta, DriveError>>,
    U: Future<Output = Result<DriveFileMeta, DriveError>>,
    R: Future<Output = Result<(), DriveError>>,
{
    files.sort_by_key(|file| {
        let revision = file.app_properties.as_ref()
            .and_then(|p| p.get("revision"))
            .and_then(|r| r.parse::<i64>().ok())
            .unwrap_or(0);
        (revision, file.modified_time.clone())
    });
    let primary = files.pop().ok_or_else(|| DriveError::ApiError("缺少云端快照".into()))?;
    let mut combined = download(primary.id.clone()).await?;
    for other in &files {
        let snapshot = download(other.id.clone()).await?;
        combined = merge_snapshots(&combined, &snapshot, Utc::now()).snapshot;
    }
    if mode == Resolution::Probe {
        return Ok((primary, combined));
    }

    if !primary.same_version(&metadata(primary.id.clone()).await?) {
        return Err(DriveError::PreconditionFailed("云端主快照已变更，请重试".into()));
    }
    let updated = upload(combined.clone()).await?;
    files.push(primary);
    for other in files {
        if other.id == updated.id || !other.same_version(&metadata(other.id.clone()).await?) {
            return Err(DriveError::PreconditionFailed("云端副本已变更，已保留副本，请重试".into()));
        }
        delete(other.id).await?;
    }
    Ok((updated, combined))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn meta(id: &str, version: &str) -> DriveFileMeta {
        serde_json::from_value(serde_json::json!({"id": id, "version": version})).unwrap()
    }

    #[derive(PartialEq, Copy, Clone)]
    enum Case { Success, Offline, Incompatible, UploadFailed, ChangedCopy, ChangedPrimary }

    async fn run(mode: Resolution, case: Case) -> (Result<(), DriveError>, Vec<String>) {
        let calls = RefCell::new(Vec::new());
        let log = &calls;
        let result = resolve_duplicates(
            vec![meta("a", "1"), meta("b", "1"), meta("main", "1")],
            mode,
            |id: String| async move {
                if id == "b" {
                    match case {
                        Case::Offline => return Err(DriveError::Offline("offline".into())),
                        Case::Incompatible => return Err(DriveError::FormatVersionTooNew(2)),
                        _ => {}
                    }
                }
                let mut snap = empty_remote_snapshot(&id, "test");
                snap.daily_memo.push(crate::core_schedule::DailyMemo {
                    id, memo_date: "2026-12-18".into(), content: "test".into(),
                    reminder_time: None, sort_order: 0,
                    created_at: snap.exported_at.clone(), updated_at: snap.exported_at.clone(),
                });
                Ok(snap)
            },
            |id: String| async move {
                let changed = (case == Case::ChangedCopy && id == "a")
                    || (case == Case::ChangedPrimary && id == "main");
                Ok(meta(&id, if changed { "2" } else { "1" }))
            },
            |snap: SyncSnapshotV1| async move {
                assert_eq!(snap.daily_memo.len(), 3);
                log.borrow_mut().push("upload new".to_string());
                if case == Case::UploadFailed { return Err(DriveError::Offline("offline".into())); }
                Ok(meta("new", "2"))
            },
            |id: String| async move {
                log.borrow_mut().push(format!("delete {id}"));
                Ok(())
            },
        ).await.map(|(_, snap)| assert_eq!(snap.daily_memo.len(), 3));
        (result, calls.into_inner())
    }

    #[tokio::test]
    async fn concurrent_successors_bypass_fast_path_and_merge_both_devices() {
        let mut left = meta("device-a", "1");
        left.md5_checksum = Some("cached".into());
        let right = meta("device-b", "1");
        let files = vec![left, right];
        assert!(sole_unchanged_snapshot(&files[..1], "device-a", Some("cached")).is_some());
        assert!(sole_unchanged_snapshot(&files, "device-a", Some("cached")).is_none());
        let deleted = RefCell::new(Vec::new());
        let log = &deleted;
        let (next, merged) = resolve_duplicates(
            files, Resolution::Repair,
            |id| async move {
                let mut snap = empty_remote_snapshot(&id, "test");
                snap.revision = 9;
                snap.daily_memo.push(crate::core_schedule::DailyMemo {
                    id, memo_date: "2026-12-18".into(), content: "independent".into(),
                    reminder_time: None, sort_order: 0,
                    created_at: snap.exported_at.clone(), updated_at: snap.exported_at.clone(),
                });
                Ok(snap)
            },
            |id| async move {
                let mut file = meta(&id, "1");
                if id == "device-a" { file.md5_checksum = Some("cached".into()); }
                Ok(file)
            },
            |snap| async move {
                assert_eq!(snap.daily_memo.len(), 2);
                Ok(meta("combined", "1"))
            },
            |id| async move { log.borrow_mut().push(id); Ok(()) },
        ).await.unwrap();
        assert_eq!(next.id, "combined");
        assert_eq!(merged.daily_memo.len(), 2);
        assert_eq!(deleted.into_inner(), ["device-a", "device-b"]);
    }

    #[tokio::test]
    async fn failed_or_incompatible_download_does_not_mutate_drive() {
        for case in [Case::Offline, Case::Incompatible, Case::ChangedPrimary] {
            let (result, calls) = run(Resolution::Repair, case).await;
            assert!(result.is_err());
            assert!(calls.is_empty());
        }
    }

    #[tokio::test]
    async fn failed_upload_or_changed_copy_prevents_deletion() {
        for case in [Case::UploadFailed, Case::ChangedCopy] {
            let (result, calls) = run(Resolution::Repair, case).await;
            assert!(result.is_err());
            assert_eq!(calls, ["upload new"]);
        }
    }

    #[tokio::test]
    async fn probe_merges_in_memory_and_repair_uploads_before_deleting() {
        let (probe, calls) = run(Resolution::Probe, Case::Success).await;
        probe.unwrap();
        assert!(calls.is_empty());
        let (repair, calls) = run(Resolution::Repair, Case::Success).await;
        repair.unwrap();
        assert_eq!(calls, ["upload new", "delete a", "delete b", "delete main"]);
    }
}
