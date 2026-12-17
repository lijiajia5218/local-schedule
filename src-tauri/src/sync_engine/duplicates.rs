use super::*;
use std::future::Future;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Resolution {
    Probe,
    Repair,
}

fn unchanged(original: &DriveFileMeta, current: &DriveFileMeta) -> bool {
    original.id == current.id
        && original.version.is_some()
        && original.version == current.version
        && original.md5_checksum == current.md5_checksum
}

// Read every copy before allowing any write. The first-login probe is read-only.
pub(super) async fn resolve_duplicates<D, M, U, R>(
    mut files: Vec<DriveFileMeta>,
    mode: Resolution,
    download: impl Fn(String) -> D,
    metadata: impl Fn(String) -> M,
    upload: impl Fn(String, SyncSnapshotV1) -> U,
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

    if !unchanged(&primary, &metadata(primary.id.clone()).await?) {
        return Err(DriveError::PreconditionFailed("云端主快照已变更，请重试".into()));
    }
    let updated = upload(primary.id.clone(), combined.clone()).await?;
    for other in files {
        if other.id == primary.id || !unchanged(&other, &metadata(other.id.clone()).await?) {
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
            |id: String, snap: SyncSnapshotV1| async move {
                assert_eq!(snap.daily_memo.len(), 3);
                log.borrow_mut().push(format!("upload {id}"));
                if case == Case::UploadFailed { return Err(DriveError::Offline("offline".into())); }
                Ok(meta(&id, "2"))
            },
            |id: String| async move {
                log.borrow_mut().push(format!("delete {id}"));
                Ok(())
            },
        ).await.map(|(_, snap)| assert_eq!(snap.daily_memo.len(), 3));
        (result, calls.into_inner())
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
            assert_eq!(calls, ["upload main"]);
        }
    }

    #[tokio::test]
    async fn probe_merges_in_memory_and_repair_uploads_before_deleting() {
        let (probe, calls) = run(Resolution::Probe, Case::Success).await;
        probe.unwrap();
        assert!(calls.is_empty());
        let (repair, calls) = run(Resolution::Repair, Case::Success).await;
        repair.unwrap();
        assert_eq!(calls, ["upload main", "delete a", "delete b"]);
    }
}
