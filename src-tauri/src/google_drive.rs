use std::collections::HashMap;
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use serde::{Deserialize, Serialize};
use url::form_urlencoded;
use uuid::Uuid;

use crate::core_schedule::SyncSnapshotV1;
use crate::format_reqwest_error;

const DEFAULT_DRIVE_API_BASE: &str = "https://www.googleapis.com";
pub const SYNC_FILE_NAME: &str = "local-schedule-sync-v1.json";
const FILE_FIELDS: &str = "id,name,modifiedTime,md5Checksum,version,size,appProperties";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveFileMeta {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub modified_time: Option<String>,
    #[serde(default)]
    pub md5_checksum: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub app_properties: Option<HashMap<String, String>>,
}

impl DriveFileMeta {
    pub fn same_version(&self, other: &Self) -> bool {
        self.id == other.id && self.version.is_some()
            && self.version == other.version && self.md5_checksum == other.md5_checksum
    }
}

#[derive(Debug, Deserialize)]
struct FileListResponse {
    #[serde(default)]
    files: Vec<DriveFileMeta>,
}

#[derive(Debug, Clone)]
pub enum DriveError {
    Offline(String),
    Unauthorized,
    AuthHandled(String),
    PreconditionFailed(String),
    RateLimitedOrServer(String),
    FormatVersionTooNew(i64),
    ApiError(String),
}

impl std::fmt::Display for DriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DriveError::Offline(m)
            | DriveError::AuthHandled(m)
            | DriveError::PreconditionFailed(m)
            | DriveError::RateLimitedOrServer(m)
            | DriveError::ApiError(m) => write!(f, "{}", m),
            DriveError::Unauthorized => write!(f, "Google 访问令牌已失效"),
            DriveError::FormatVersionTooNew(v) => write!(
                f,
                "云端同步格式版本（v{}）高于当前客户端支持范围，请先升级客户端后同步",
                v
            ),
        }
    }
}

pub struct DriveClient {
    client: reqwest::Client,
    api_base: String,
}

impl DriveClient {
    pub fn new_default() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("初始化 Google Drive HTTP 客户端失败: {}", e))?;
        Ok(Self {
            client,
            api_base: DEFAULT_DRIVE_API_BASE.to_string(),
        })
    }

    #[cfg(test)]
    pub fn new_with_base(api_base: String) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("build test drive client");
        Self { client, api_base }
    }

    fn map_send_error(err: reqwest::Error) -> DriveError {
        DriveError::Offline(format!(
            "无法连接 Google Drive 服务: {}",
            format_reqwest_error(&err)
        ))
    }

    fn map_http_error(status: u16, body: &[u8], action: &str) -> DriveError {
        let text = String::from_utf8_lossy(body);
        match status {
            401 => DriveError::Unauthorized,
            412 => DriveError::PreconditionFailed(format!("{}检测到远端版本冲突 (412)", action)),
            429 | 500..=599 => {
                DriveError::RateLimitedOrServer(format!("{}遭遇临时限流或服务异常 (HTTP {})", action, status))
            }
            _ => DriveError::ApiError(format!("{}失败 (HTTP {}): {}", action, status, text)),
        }
    }

    pub async fn find_snapshot_files(
        &self,
        access_token: &str,
    ) -> Result<Vec<DriveFileMeta>, DriveError> {
        let query = format!("name='{}' and trashed=false", SYNC_FILE_NAME);
        let qs: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("spaces", "appDataFolder")
            .append_pair("q", &query)
            .append_pair("fields", &format!("files({})", FILE_FIELDS))
            .append_pair("orderBy", "modifiedTime desc")
            .finish();
        let url = format!("{}/drive/v3/files?{}", self.api_base, qs);

        let resp = self
            .client
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(Self::map_send_error)?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(Self::map_send_error)?;
        if !(200..300).contains(&status) {
            return Err(Self::map_http_error(status, &bytes, "查询云盘同步文件"));
        }
        let list: FileListResponse = serde_json::from_slice(&bytes)
            .map_err(|e| DriveError::ApiError(format!("解析云盘文件列表失败: {}", e)))?;
        Ok(list.files)
    }

    pub async fn get_file_metadata(
        &self,
        access_token: &str,
        file_id: &str,
    ) -> Result<DriveFileMeta, DriveError> {
        let qs: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("fields", FILE_FIELDS)
            .finish();
        let url = format!("{}/drive/v3/files/{}?{}", self.api_base, file_id, qs);

        let resp = self
            .client
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(Self::map_send_error)?;
        let status = resp.status().as_u16();
        if status == 404 {
            return Err(DriveError::PreconditionFailed("云端基线已由其他设备替换，请重新合并".into()));
        }
        let bytes = resp.bytes().await.map_err(Self::map_send_error)?;
        if !(200..300).contains(&status) {
            return Err(Self::map_http_error(status, &bytes, "读取云盘文件元数据"));
        }
        serde_json::from_slice(&bytes)
            .map_err(|e| DriveError::ApiError(format!("解析云盘文件元数据失败: {}", e)))
    }

    pub async fn download_snapshot(
        &self,
        access_token: &str,
        file_id: &str,
    ) -> Result<SyncSnapshotV1, DriveError> {
        let url = format!("{}/drive/v3/files/{}?alt=media", self.api_base, file_id);
        let resp = self
            .client
            .get(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(Self::map_send_error)?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(Self::map_send_error)?;
        if !(200..300).contains(&status) {
            return Err(Self::map_http_error(status, &bytes, "下载云盘同步快照"));
        }
        let snapshot: SyncSnapshotV1 = serde_json::from_slice(&bytes)
            .map_err(|e| DriveError::ApiError(format!("解析云盘快照 JSON 失败: {}", e)))?;
        if snapshot.format_version > 1 {
            return Err(DriveError::FormatVersionTooNew(snapshot.format_version));
        }
        Ok(snapshot)
    }

    fn build_multipart_body(
        snapshot: &SyncSnapshotV1,
    ) -> Result<(String, Vec<u8>), DriveError> {
        let mut app_props = HashMap::new();
        app_props.insert("app".to_string(), "com.localschedule.app".to_string());
        app_props.insert("formatVersion".to_string(), snapshot.format_version.to_string());
        app_props.insert("schemaVersion".to_string(), snapshot.schema_version.to_string());
        app_props.insert("revision".to_string(), snapshot.revision.to_string());
        app_props.insert("deviceId".to_string(), snapshot.device_id.clone());

        let meta_json = serde_json::json!({
            "name": SYNC_FILE_NAME,
            "parents": ["appDataFolder"],
            "mimeType": "application/json",
            "appProperties": app_props,
        });

        let meta_bytes = serde_json::to_vec(&meta_json)
            .map_err(|e| DriveError::ApiError(format!("序列化 Drive 元数据失败: {}", e)))?;
        let snap_bytes = serde_json::to_vec(snapshot)
            .map_err(|e| DriveError::ApiError(format!("序列化同步快照失败: {}", e)))?;

        let boundary = format!("ls_boundary_{}", Uuid::new_v4().simple());
        let mut body = Vec::with_capacity(meta_bytes.len() + snap_bytes.len() + 256);
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n",
                boundary = boundary
            )
            .as_bytes(),
        );
        body.extend_from_slice(&meta_bytes);
        body.extend_from_slice(
            format!(
                "\r\n--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n",
                boundary = boundary
            )
            .as_bytes(),
        );
        body.extend_from_slice(&snap_bytes);
        body.extend_from_slice(format!("\r\n--{}--\r\n", boundary).as_bytes());

        Ok((boundary, body))
    }

    pub async fn create_snapshot(
        &self,
        access_token: &str,
        snapshot: &SyncSnapshotV1,
    ) -> Result<DriveFileMeta, DriveError> {
        let qs: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("uploadType", "multipart")
            .append_pair("fields", FILE_FIELDS)
            .finish();
        let url = format!("{}/upload/drive/v3/files?{}", self.api_base, qs);
        let (boundary, body) = Self::build_multipart_body(snapshot)?;

        let resp = self
            .client
            .post(url)
            .bearer_auth(access_token)
            .header(
                CONTENT_TYPE,
                format!("multipart/related; boundary={}", boundary),
            )
            .body(body)
            .send()
            .await
            .map_err(Self::map_send_error)?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(Self::map_send_error)?;
        if !(200..300).contains(&status) {
            return Err(Self::map_http_error(status, &bytes, "创建云盘同步快照"));
        }
        serde_json::from_slice(&bytes)
            .map_err(|e| DriveError::ApiError(format!("解析创建响应失败: {}", e)))
    }

    // Every writer gets a distinct file. Concurrent successors of the same
    // baseline survive independently and are merged by the next discovery.
    pub async fn replace_snapshot(
        &self,
        access_token: &str,
        baseline: &DriveFileMeta,
        snapshot: &SyncSnapshotV1,
    ) -> Result<DriveFileMeta, DriveError> {
        let created = self.create_snapshot(access_token, snapshot).await?;
        let current = self.get_file_metadata(access_token, &baseline.id).await?;
        if created.id == baseline.id || !baseline.same_version(&current) {
            return Err(DriveError::PreconditionFailed("云端基线已变更，已保留两个版本待合并".into()));
        }
        self.delete_file(access_token, &baseline.id).await?;
        Ok(created)
    }

    pub async fn delete_file(&self, access_token: &str, file_id: &str) -> Result<(), DriveError> {
        let url = format!("{}/drive/v3/files/{}", self.api_base, file_id);
        let resp = self
            .client
            .delete(url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(Self::map_send_error)?;
        let status = resp.status().as_u16();
        if status == 404 || (200..300).contains(&status) {
            return Ok(());
        }
        let bytes = resp.bytes().await.map_err(Self::map_send_error)?;
        Err(Self::map_http_error(status, &bytes, "删除重复云盘副本"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn metadata_recheck_creates_successor_before_removing_baseline() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let meta_calls = Arc::new(AtomicUsize::new(0));
        let meta_calls_srv = meta_calls.clone();

        let srv = tokio::spawn(async move {
            for _ in 0..8 {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("");

                let (status, body) = if first_line.starts_with("GET /drive/v3/files/file-1?fields=") {
                    let count = meta_calls_srv.fetch_add(1, Ordering::SeqCst) + 1;
                    // First 2 pre-upload checks show bumped version (conflict); 3rd stays stable!
                    let ver = if count <= 2 { "11" } else { "12" };
                    let md5 = if count <= 2 { "md5-changed" } else { "md5-12" };
                    (
                        "200 OK",
                        format!(
                            r#"{{"id":"file-1","version":"{}","md5Checksum":"{}","modifiedTime":"2026-12-03T00:00:00Z"}}"#,
                            ver, md5
                        ),
                    )
                } else if first_line.starts_with("DELETE /drive/v3/files/file-1 ") {
                    ("204 No Content", String::new())
                } else if first_line.starts_with("POST /upload/drive/v3/files?") {
                    (
                        "200 OK",
                        r#"{"id":"successor","version":"13","md5Checksum":"md5-13","modifiedTime":"2026-12-03T00:01:00Z"}"#.to_string(),
                    )
                } else {
                    ("404 Not Found", "{}".to_string())
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
                    status = status,
                    len = body.len(),
                    body = body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let drive = DriveClient::new_with_base(format!("http://{}", addr));
        let snap = SyncSnapshotV1 {
            format_version: 1,
            schema_version: 5,
            revision: 3,
            exported_at: "2026-12-03T00:00:00Z".to_string(),
            device_id: "d1".to_string(),
            device_name: "Mac".to_string(),
            weekly_focus: vec![],
            daily_task: vec![],
            daily_memo: vec![],
            persistent_goals: vec![],
            tombstones: vec![],
            synced_settings: None,
        };

        // Simulate 3-attempt pre-upload recheck loop matching SyncEngine's conflict logic
        let mut baseline_ver = "10".to_string();
        let mut baseline_md5 = "md5-10".to_string();
        let mut uploaded: Option<DriveFileMeta> = None;
        for attempt in 0..3 {
            let latest = drive.get_file_metadata("tok", "file-1").await.unwrap();
            if latest.version.as_deref() != Some(baseline_ver.as_str())
                || latest.md5_checksum.as_deref() != Some(baseline_md5.as_str())
            {
                if attempt < 2 {
                    baseline_ver = "12".to_string();
                    baseline_md5 = "md5-12".to_string();
                    continue;
                }
            }
            uploaded = Some(drive.replace_snapshot("tok", &latest, &snap).await.unwrap());
            break;
        }
        let meta = uploaded.expect("uploaded on 3rd attempt");
        assert_eq!(meta.version.as_deref(), Some("13"));
        assert_eq!(meta.id, "successor");
        assert_eq!(meta_calls.load(Ordering::SeqCst), 4);

        // Another device updates the old file between discovery and publication.
        // The new file must survive and the changed baseline must not be deleted.
        let stale: DriveFileMeta = serde_json::from_value(serde_json::json!({
            "id":"file-1","version":"11","md5Checksum":"md5-changed"
        })).unwrap();
        assert!(matches!(
            drive.replace_snapshot("tok", &stale, &snap).await,
            Err(DriveError::PreconditionFailed(_))
        ));
        srv.await.unwrap();
    }
}
