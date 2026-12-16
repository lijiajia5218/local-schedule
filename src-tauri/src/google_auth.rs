use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use reqwest::header::CONTENT_TYPE;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{watch, Mutex as AsyncMutex};
use url::{form_urlencoded, Url};
use uuid::Uuid;

use crate::core_schedule::GoogleAccountProfile;
use crate::format_reqwest_error;

const DEFAULT_AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const DEFAULT_TOKEN_ENDPOINT: &str = "https://oauth2.googleapis.com/token";
const DEFAULT_USERINFO_ENDPOINT: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const DEFAULT_REVOKE_ENDPOINT: &str = "https://oauth2.googleapis.com/revoke";
const OAUTH_SCOPE: &str = "openid email profile https://www.googleapis.com/auth/drive.appdata";

const KEYRING_SERVICE: &str = "com.localschedule.app";
const KEYRING_ACCOUNT: &str = "google_oauth_credentials";
const LOGIN_TIMEOUT_SECS: u64 = 180;
const ACCESS_TOKEN_REFRESH_MARGIN_SECS: u64 = 300;

#[derive(Debug, Clone)]
pub struct OAuthClientConfig {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Clone)]
pub struct AuthEndpoints {
    pub auth_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub revoke_url: String,
}

impl Default for AuthEndpoints {
    fn default() -> Self {
        Self {
            auth_url: DEFAULT_AUTH_ENDPOINT.to_string(),
            token_url: DEFAULT_TOKEN_ENDPOINT.to_string(),
            userinfo_url: DEFAULT_USERINFO_ENDPOINT.to_string(),
            revoke_url: DEFAULT_REVOKE_ENDPOINT.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredOAuthCredentials {
    pub sub: String,
    pub refresh_token: String,
}

#[derive(Debug, Clone)]
struct CachedAccessToken {
    token: String,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
pub enum AuthError {
    MissingCredentials(String),
    CancelledByUser(String),
    Timeout(String),
    InvalidGrant(String),
    Offline(String),
    KeyringError(String),
    ProtocolError(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthError::MissingCredentials(m)
            | AuthError::CancelledByUser(m)
            | AuthError::Timeout(m)
            | AuthError::InvalidGrant(m)
            | AuthError::Offline(m)
            | AuthError::KeyringError(m)
            | AuthError::ProtocolError(m) => write!(f, "{}", m),
        }
    }
}

pub trait CredentialStore: Send + Sync {
    fn save(&self, creds: &StoredOAuthCredentials) -> Result<(), String>;
    fn load(&self) -> Result<Option<StoredOAuthCredentials>, String>;
    fn delete(&self) -> Result<(), String>;
}

pub struct OsKeyringStore;

impl CredentialStore for OsKeyringStore {
    fn save(&self, creds: &StoredOAuthCredentials) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| format!("初始化系统凭据存储失败: {}", e))?;
        let payload = serde_json::to_string(creds)
            .map_err(|e| format!("序列化 OAuth 凭据失败: {}", e))?;
        entry
            .set_password(&payload)
            .map_err(|e| format!("写入系统钥匙串凭据失败（请检查系统凭据服务是否可用）: {}", e))
    }

    fn load(&self) -> Result<Option<StoredOAuthCredentials>, String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| format!("初始化系统凭据存储失败: {}", e))?;
        match entry.get_password() {
            Ok(raw) => {
                let parsed: StoredOAuthCredentials = serde_json::from_str(&raw)
                    .map_err(|e| format!("解析系统钥匙串凭据失败: {}", e))?;
                Ok(Some(parsed))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("读取系统钥匙串凭据失败: {}", e)),
        }
    }

    fn delete(&self) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
            .map_err(|e| format!("初始化系统凭据存储失败: {}", e))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("删除系统钥匙串凭据失败: {}", e)),
        }
    }
}

fn parse_env_file(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cleaned = trimmed.strip_prefix("export ").unwrap_or(trimmed).trim();
        if let Some((k, v)) = cleaned.split_once('=') {
            let key = k.trim().to_string();
            let mut val = v.trim().to_string();
            if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
                || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
            {
                val = val[1..val.len() - 1].to_string();
            }
            if !key.is_empty() && !val.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

fn parse_oauth_json(path: &Path) -> Option<OAuthClientConfig> {
    let content = fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    let obj = val.get("installed").unwrap_or(&val);
    let client_id = obj
        .get("client_id")
        .or_else(|| obj.get("clientId"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let client_secret = obj
        .get("client_secret")
        .or_else(|| obj.get("clientSecret"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    Some(OAuthClientConfig {
        client_id,
        client_secret,
    })
}

pub fn load_oauth_client_config() -> Result<OAuthClientConfig, AuthError> {
    // 1. Runtime environment variables
    if let (Ok(id), Ok(secret)) = (
        std::env::var("GOOGLE_OAUTH_CLIENT_ID"),
        std::env::var("GOOGLE_OAUTH_CLIENT_SECRET"),
    ) {
        let id = id.trim().to_string();
        let secret = secret.trim().to_string();
        if !id.is_empty() && !secret.is_empty() {
            return Ok(OAuthClientConfig {
                client_id: id,
                client_secret: secret,
            });
        }
    }

    // 2. Local gitignored dev files (.env.local / .oauth.local.json)
    let mut candidate_roots: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidate_roots.push(cwd.clone());
        if let Some(parent) = cwd.parent() {
            candidate_roots.push(parent.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidate_roots.push(dir.to_path_buf());
        }
    }

    for root in &candidate_roots {
        let env_map = parse_env_file(&root.join(".env.local"));
        if let (Some(id), Some(secret)) = (
            env_map.get("GOOGLE_OAUTH_CLIENT_ID"),
            env_map.get("GOOGLE_OAUTH_CLIENT_SECRET"),
        ) {
            return Ok(OAuthClientConfig {
                client_id: id.clone(),
                client_secret: secret.clone(),
            });
        }
        for rel in ["src-tauri/.oauth.local.json", ".oauth.local.json"] {
            if let Some(cfg) = parse_oauth_json(&root.join(rel)) {
                return Ok(cfg);
            }
        }
    }

    // 3. Build-time injected credentials
    if let (Some(id), Some(secret)) = (
        option_env!("GOOGLE_OAUTH_CLIENT_ID"),
        option_env!("GOOGLE_OAUTH_CLIENT_SECRET"),
    ) {
        let id = id.trim().to_string();
        let secret = secret.trim().to_string();
        if !id.is_empty() && !secret.is_empty() {
            return Ok(OAuthClientConfig {
                client_id: id,
                client_secret: secret,
            });
        }
    }

    Err(AuthError::MissingCredentials(
        "当前构建未配置 Google OAuth 客户端凭据".to_string(),
    ))
}

pub fn generate_pkce_verifier() -> String {
    let mut bytes = [0u8; 48];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..32].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[32..48].copy_from_slice(Uuid::new_v4().as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn compute_pkce_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn generate_state() -> String {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..32].copy_from_slice(Uuid::new_v4().as_bytes());
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn build_auth_url(
    auth_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
) -> Result<String, AuthError> {
    let url = Url::parse_with_params(
        auth_endpoint,
        &[
            ("response_type", "code"),
            ("client_id", client_id),
            ("redirect_uri", redirect_uri),
            ("scope", OAUTH_SCOPE),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
            ("state", state),
            ("access_type", "offline"),
            ("prompt", "consent select_account"),
        ],
    )
    .map_err(|e| AuthError::ProtocolError(format!("构造 Google 授权链接失败: {}", e)))?;
    Ok(url.to_string())
}

fn render_callback_html(title: &str, heading: &str, message: &str, is_ok: bool) -> String {
    let accent = if is_ok { "#4F8A6E" } else { "#C48A3A" };
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<title>{title}</title>
<style>
  body {{
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", sans-serif;
    background: #FAF9F6;
    color: #1F242B;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 100vh;
    margin: 0;
  }}
  .card {{
    background: #FFFFFF;
    border: 1px solid rgba(31,36,43,0.12);
    border-radius: 14px;
    padding: 32px 36px;
    max-width: 420px;
    text-align: center;
    box-shadow: 0 12px 30px rgba(28,32,38,0.08);
  }}
  .badge {{
    display: inline-block;
    width: 44px;
    height: 44px;
    line-height: 44px;
    border-radius: 50%;
    background: {accent};
    color: #fff;
    font-size: 22px;
    margin-bottom: 14px;
  }}
  h1 {{ font-size: 18px; margin: 0 0 8px; }}
  p {{ font-size: 14px; color: #525B66; line-height: 1.6; margin: 0; }}
</style>
</head>
<body>
  <div class="card">
    <div class="badge">{symbol}</div>
    <h1>{heading}</h1>
    <p>{message}</p>
  </div>
</body>
</html>"#,
        title = title,
        accent = accent,
        symbol = if is_ok { "✓" } else { "!" },
        heading = heading,
        message = message
    )
}

async fn write_http_html(
    stream: &mut tokio::net::TcpStream,
    status_line: &str,
    html: &str,
) {
    let body = html.as_bytes();
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        status = status_line,
        len = body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

async fn await_loopback_callback(
    listener: TcpListener,
    expected_state: String,
    mut cancel_rx: watch::Receiver<bool>,
    timeout: Duration,
) -> Result<String, AuthError> {
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => {
                return Err(AuthError::Timeout("登录超时，请重试".to_string()));
            }
            changed = cancel_rx.changed() => {
                if changed.is_ok() && *cancel_rx.borrow() {
                    return Err(AuthError::CancelledByUser("已取消 Google 账号登录".to_string()));
                }
            }
            accepted = listener.accept() => {
                let (mut stream, _) = accepted.map_err(|e| {
                    AuthError::ProtocolError(format!("接收授权回调连接失败: {}", e))
                })?;

                let mut buf = [0u8; 8192];
                let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await {
                    Ok(Ok(n)) if n > 0 => n,
                    _ => continue,
                };
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");

                let full_url = match Url::parse(&format!("http://127.0.0.1{}", target)) {
                    Ok(u) => u,
                    Err(_) => {
                        write_http_html(&mut stream, "400 Bad Request", "Invalid request").await;
                        continue;
                    }
                };

                if full_url.path() != "/oauth/callback" {
                    write_http_html(&mut stream, "404 Not Found", "Not Found").await;
                    continue;
                }

                let params: HashMap<String, String> = full_url
                    .query_pairs()
                    .map(|(k, v)| (k.into_owned(), v.into_owned()))
                    .collect();

                if let Some(err_code) = params.get("error") {
                    let msg = if err_code == "access_denied" {
                        "已取消 Google 账号登录".to_string()
                    } else {
                        format!("Google 授权失败: {}", err_code)
                    };
                    let html = render_callback_html("本地日程 · 授权未完成", "未完成 Google 授权", &format!("{}，请返回「本地日程」客户端。", msg), false);
                    write_http_html(&mut stream, "200 OK", &html).await;
                    return Err(AuthError::CancelledByUser(msg));
                }

                let returned_state = params.get("state").map(String::as_str).unwrap_or("");
                let code = params.get("code").map(String::as_str).unwrap_or("");
                if returned_state != expected_state || code.is_empty() {
                    let html = render_callback_html("本地日程 · 授权校验失败", "授权参数校验失败", "安全校验参数不匹配，请关闭页面后重新在客户端发起登录。", false);
                    write_http_html(&mut stream, "400 Bad Request", &html).await;
                    return Err(AuthError::ProtocolError("OAuth 回调 state 校验失败或缺少授权码".to_string()));
                }

                let html = render_callback_html(
                    "本地日程 · 登录成功",
                    "Google 账号授权成功",
                    "已授权「本地日程」同步您的日程数据，正在返回客户端，您可以安全关闭此标签页。",
                    true,
                );
                write_http_html(&mut stream, "200 OK", &html).await;
                return Ok(code.to_string());
            }
        }
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
    id_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OAuthErrorBody {
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UserInfoResponse {
    sub: String,
    email: Option<String>,
    name: Option<String>,
    picture: Option<String>,
}

fn parse_profile_from_id_token(id_token: &str) -> Option<GoogleAccountProfile> {
    let mut parts = id_token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?.trim().trim_end_matches('=');
    let _sig = parts.next()?;
    if parts.next().is_some() || payload_b64.is_empty() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let info: UserInfoResponse = serde_json::from_slice(&decoded).ok()?;
    if info.sub.trim().is_empty() {
        return None;
    }
    let email = info.email.unwrap_or_default();
    let name = info
        .name
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| email.clone());
    Some(GoogleAccountProfile {
        sub: info.sub,
        email,
        name,
        avatar_url: info.picture,
    })
}

pub struct AuthManager {
    client: reqwest::Client,
    endpoints: AuthEndpoints,
    cred_store: Arc<dyn CredentialStore>,
    token_cache: AsyncMutex<Option<CachedAccessToken>>,
    refresh_lock: AsyncMutex<()>,
    active_cancel_tx: StdMutex<Option<watch::Sender<bool>>>,
    config_override: Option<OAuthClientConfig>,
}

impl AuthManager {
    pub fn new_default() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| format!("初始化 HTTP 客户端失败: {}", e))?;
        Ok(Self {
            client,
            endpoints: AuthEndpoints::default(),
            cred_store: Arc::new(OsKeyringStore),
            token_cache: AsyncMutex::new(None),
            refresh_lock: AsyncMutex::new(()),
            active_cancel_tx: StdMutex::new(None),
            config_override: None,
        })
    }

    #[cfg(test)]
    pub fn new_for_test(
        endpoints: AuthEndpoints,
        cred_store: Arc<dyn CredentialStore>,
        config: OAuthClientConfig,
    ) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .expect("build test client");
        Self {
            client,
            endpoints,
            cred_store,
            token_cache: AsyncMutex::new(None),
            refresh_lock: AsyncMutex::new(()),
            active_cancel_tx: StdMutex::new(None),
            config_override: Some(config),
        }
    }

    fn resolve_config(&self) -> Result<OAuthClientConfig, AuthError> {
        if let Some(cfg) = &self.config_override {
            return Ok(cfg.clone());
        }
        load_oauth_client_config()
    }

    pub fn cancel_login(&self) {
        if let Ok(mut guard) = self.active_cancel_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(true);
            }
        }
    }

    pub async fn start_login<F>(&self, open_browser: F) -> Result<GoogleAccountProfile, AuthError>
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        self.start_login_with_timeout(open_browser, Duration::from_secs(LOGIN_TIMEOUT_SECS))
            .await
    }

    pub async fn start_login_with_timeout<F>(
        &self,
        open_browser: F,
        timeout: Duration,
    ) -> Result<GoogleAccountProfile, AuthError>
    where
        F: FnOnce(&str) -> Result<(), String>,
    {
        let cfg = self.resolve_config()?;
        let verifier = generate_pkce_verifier();
        let challenge = compute_pkce_s256_challenge(&verifier);
        let state = generate_state();

        let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| {
            AuthError::ProtocolError(format!(
                "无法启动本地授权回调服务，请检查防火墙设置: {}",
                e
            ))
        })?;
        let port = listener
            .local_addr()
            .map_err(|e| AuthError::ProtocolError(format!("获取本地回环端口失败: {}", e)))?
            .port();
        let redirect_uri = format!("http://127.0.0.1:{}/oauth/callback", port);
        let auth_url = build_auth_url(
            &self.endpoints.auth_url,
            &cfg.client_id,
            &redirect_uri,
            &challenge,
            &state,
        )?;

        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut guard = self
                .active_cancel_tx
                .lock()
                .map_err(|_| AuthError::ProtocolError("内部登录锁异常".to_string()))?;
            if let Some(prev) = guard.take() {
                let _ = prev.send(true);
            }
            *guard = Some(cancel_tx);
        }

        if let Err(err) = open_browser(&auth_url) {
            if let Ok(mut guard) = self.active_cancel_tx.lock() {
                *guard = None;
            }
            return Err(AuthError::ProtocolError(format!(
                "打开系统浏览器进行 Google 登录失败: {}",
                err
            )));
        }

        let code_res = await_loopback_callback(listener, state, cancel_rx, timeout).await;
        if let Ok(mut guard) = self.active_cancel_tx.lock() {
            *guard = None;
        }
        let code = code_res?;

        let tokens = self
            .exchange_code(&cfg, &code, &redirect_uri, &verifier)
            .await?;
        let id_token_profile = tokens
            .id_token
            .as_deref()
            .and_then(parse_profile_from_id_token);
        let profile = match id_token_profile {
            Some(p) if !p.email.trim().is_empty() => p,
            fallback => match self.fetch_userinfo(&tokens.access_token).await {
                Ok(p) => p,
                Err(err) => match fallback {
                    Some(p) => p,
                    None => return Err(err),
                },
            },
        };

        let refresh_token = tokens.refresh_token.ok_or_else(|| {
            AuthError::ProtocolError(
                "Google 未返回 refresh_token，请撤销应用授权后重试".to_string(),
            )
        })?;

        self.cred_store
            .save(&StoredOAuthCredentials {
                sub: profile.sub.clone(),
                refresh_token,
            })
            .map_err(AuthError::KeyringError)?;

        let expires_in = tokens.expires_in.unwrap_or(3600).max(60);
        let mut cache = self.token_cache.lock().await;
        *cache = Some(CachedAccessToken {
            token: tokens.access_token,
            expires_at: Instant::now() + Duration::from_secs(expires_in),
        });

        Ok(profile)
    }

    async fn exchange_code(
        &self,
        cfg: &OAuthClientConfig,
        code: &str,
        redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<TokenResponse, AuthError> {
        let body: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("client_id", &cfg.client_id)
            .append_pair("client_secret", &cfg.client_secret)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_verifier", code_verifier)
            .finish();

        let resp = self
            .client
            .post(&self.endpoints.token_url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| AuthError::Offline(format!("连接 Google 令牌服务失败: {}", format_reqwest_error(&e))))?;

        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AuthError::Offline(format!("读取 Google 令牌响应失败: {}", format_reqwest_error(&e))))?;

        if !status.is_success() {
            let err_body: Option<OAuthErrorBody> = serde_json::from_slice(&bytes).ok();
            let err_msg = err_body
                .as_ref()
                .and_then(|b| b.error_description.clone().or(b.error.clone()))
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(AuthError::ProtocolError(format!(
                "换取 Google 登录令牌失败: {}",
                err_msg
            )));
        }

        serde_json::from_slice(&bytes)
            .map_err(|e| AuthError::ProtocolError(format!("解析 Google 令牌响应失败: {}", e)))
    }

    async fn fetch_userinfo(&self, access_token: &str) -> Result<GoogleAccountProfile, AuthError> {
        let resp = self
            .client
            .get(&self.endpoints.userinfo_url)
            .bearer_auth(access_token)
            .send()
            .await
            .map_err(|e| AuthError::Offline(format!("获取 Google 账号信息失败: {}", format_reqwest_error(&e))))?;

        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AuthError::Offline(format!("读取 Google 账号信息失败: {}", format_reqwest_error(&e))))?;

        if !status.is_success() {
            return Err(AuthError::ProtocolError(format!(
                "获取 Google 账号信息失败: HTTP {}",
                status.as_u16()
            )));
        }

        let info: UserInfoResponse = serde_json::from_slice(&bytes).map_err(|e| {
            AuthError::ProtocolError(format!("解析 Google 账号信息失败: {}", e))
        })?;
        let email = info.email.unwrap_or_default();
        let name = info
            .name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| email.clone());

        Ok(GoogleAccountProfile {
            sub: info.sub,
            email,
            name,
            avatar_url: info.picture,
        })
    }

    pub async fn get_valid_access_token(
        &self,
        expected_sub: Option<&str>,
        force_refresh: bool,
    ) -> Result<String, AuthError> {
        if !force_refresh {
            let cache = self.token_cache.lock().await;
            if let Some(cached) = &*cache {
                if cached.expires_at
                    > Instant::now() + Duration::from_secs(ACCESS_TOKEN_REFRESH_MARGIN_SECS)
                {
                    return Ok(cached.token.clone());
                }
            }
        }

        let _guard = self.refresh_lock.lock().await;
        if !force_refresh {
            let cache = self.token_cache.lock().await;
            if let Some(cached) = &*cache {
                if cached.expires_at
                    > Instant::now() + Duration::from_secs(ACCESS_TOKEN_REFRESH_MARGIN_SECS)
                {
                    return Ok(cached.token.clone());
                }
            }
        }

        let cfg = self.resolve_config()?;
        let stored = self
            .cred_store
            .load()
            .map_err(AuthError::KeyringError)?
            .ok_or_else(|| {
                AuthError::InvalidGrant("未在系统凭据库中找到登录凭证，请重新登录".to_string())
            })?;

        if let Some(sub) = expected_sub {
            if !sub.is_empty() && stored.sub != sub {
                return Err(AuthError::InvalidGrant(
                    "系统凭据账号与当前绑定账号不匹配，请重新登录".to_string(),
                ));
            }
        }

        let body: String = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "refresh_token")
            .append_pair("refresh_token", &stored.refresh_token)
            .append_pair("client_id", &cfg.client_id)
            .append_pair("client_secret", &cfg.client_secret)
            .finish();

        let resp = self
            .client
            .post(&self.endpoints.token_url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| AuthError::Offline(format!("刷新 Google 登录令牌失败（网络异常）: {}", format_reqwest_error(&e))))?;

        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| AuthError::Offline(format!("读取刷新令牌响应失败: {}", format_reqwest_error(&e))))?;

        if !status.is_success() {
            let err_body: Option<OAuthErrorBody> = serde_json::from_slice(&bytes).ok();
            let err_code = err_body.as_ref().and_then(|b| b.error.as_deref());
            if status.as_u16() == 400 && err_code == Some("invalid_grant") {
                let _ = self.cred_store.delete();
                let mut cache = self.token_cache.lock().await;
                *cache = None;
                return Err(AuthError::InvalidGrant(
                    "Google 登录授权已过期或被撤销，请重新登录".to_string(),
                ));
            }
            let detail = err_body
                .and_then(|b| b.error_description.or(b.error))
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(AuthError::ProtocolError(format!(
                "刷新 Google 登录令牌失败: {}",
                detail
            )));
        }

        let token_res: TokenResponse = serde_json::from_slice(&bytes)
            .map_err(|e| AuthError::ProtocolError(format!("解析刷新令牌响应失败: {}", e)))?;

        if let Some(new_rt) = token_res.refresh_token {
            if !new_rt.is_empty() && new_rt != stored.refresh_token {
                let _ = self.cred_store.save(&StoredOAuthCredentials {
                    sub: stored.sub,
                    refresh_token: new_rt,
                });
            }
        }

        let expires_in = token_res.expires_in.unwrap_or(3600).max(60);
        let access_token = token_res.access_token;
        let mut cache = self.token_cache.lock().await;
        *cache = Some(CachedAccessToken {
            token: access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(expires_in),
        });
        Ok(access_token)
    }

    pub async fn clear_credentials_on_invalid_grant(&self) {
        let _ = self.cred_store.delete();
        let mut cache = self.token_cache.lock().await;
        *cache = None;
    }

    pub async fn logout(&self) -> Result<(), String> {
        {
            let mut cache = self.token_cache.lock().await;
            *cache = None;
        }
        if let Ok(Some(creds)) = self.cred_store.load() {
            let body: String = form_urlencoded::Serializer::new(String::new())
                .append_pair("token", &creds.refresh_token)
                .finish();
            let _ = self
                .client
                .post(&self.endpoints.revoke_url)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(body)
                .send()
                .await;
        }
        self.cred_store.delete()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemoryCredStore {
        inner: StdMutex<Option<StoredOAuthCredentials>>,
    }

    impl MemoryCredStore {
        fn new() -> Self {
            Self {
                inner: StdMutex::new(None),
            }
        }
    }

    impl CredentialStore for MemoryCredStore {
        fn save(&self, creds: &StoredOAuthCredentials) -> Result<(), String> {
            *self.inner.lock().unwrap() = Some(creds.clone());
            Ok(())
        }
        fn load(&self) -> Result<Option<StoredOAuthCredentials>, String> {
            Ok(self.inner.lock().unwrap().clone())
        }
        fn delete(&self) -> Result<(), String> {
            *self.inner.lock().unwrap() = None;
            Ok(())
        }
    }

    #[test]
    fn test_pkce_rfc7636_s256_vector() {
        // RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected_challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(compute_pkce_s256_challenge(verifier), expected_challenge);
    }

    #[tokio::test]
    async fn test_loopback_callback_success_mismatch_denied_and_cancel() {
        // 1. State mismatch followed by valid callback
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (_cancel_tx, cancel_rx) = watch::channel(false);

        let srv = tokio::spawn(await_loopback_callback(
            listener,
            "good-state".to_string(),
            cancel_rx,
            Duration::from_secs(5),
        ));

        let client = reqwest::Client::new();
        let bad_resp = client
            .get(format!(
                "http://{}/oauth/callback?code=abc&state=wrong-state",
                addr
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_resp.status().as_u16(), 400);
        let res = srv.await.unwrap();
        assert!(matches!(res, Err(AuthError::ProtocolError(_))));

        // 2. Valid callback after ignoring /favicon.ico
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let (_cancel_tx2, cancel_rx2) = watch::channel(false);
        let srv2 = tokio::spawn(await_loopback_callback(
            listener2,
            "s-ok".to_string(),
            cancel_rx2,
            Duration::from_secs(5),
        ));
        let fav = client
            .get(format!("http://{}/favicon.ico", addr2))
            .send()
            .await
            .unwrap();
        assert_eq!(fav.status().as_u16(), 404);
        let ok_resp = client
            .get(format!(
                "http://{}/oauth/callback?code=auth-code-123&state=s-ok",
                addr2
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_resp.status().as_u16(), 200);
        assert_eq!(srv2.await.unwrap().unwrap(), "auth-code-123");

        // 3. access_denied
        let listener3 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr3 = listener3.local_addr().unwrap();
        let (_cancel_tx3, cancel_rx3) = watch::channel(false);
        let srv3 = tokio::spawn(await_loopback_callback(
            listener3,
            "s3".to_string(),
            cancel_rx3,
            Duration::from_secs(5),
        ));
        let denied = client
            .get(format!(
                "http://{}/oauth/callback?error=access_denied&state=s3",
                addr3
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status().as_u16(), 200);
        assert!(matches!(srv3.await.unwrap(), Err(AuthError::CancelledByUser(_))));

        // 4. Manual cancel
        let listener4 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (cancel_tx4, cancel_rx4) = watch::channel(false);
        let srv4 = tokio::spawn(await_loopback_callback(
            listener4,
            "s4".to_string(),
            cancel_rx4,
            Duration::from_secs(5),
        ));
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel_tx4.send(true).unwrap();
        assert!(matches!(srv4.await.unwrap(), Err(AuthError::CancelledByUser(_))));
    }

    #[tokio::test]
    async fn test_mock_token_exchange_and_invalid_grant_refresh() {
        let mock_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = mock_listener.local_addr().unwrap();
        let base = format!("http://{}", mock_addr);

        let server_task = tokio::spawn(async move {
            let mut req_idx = 0;
            loop {
                let Ok((mut stream, _)) = mock_listener.accept().await else {
                    break;
                };
                req_idx += 1;
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let (status, body) = if req.starts_with("POST /token") {
                    if req.contains("grant_type=authorization_code") {
                        (
                            "200 OK",
                            r#"{"access_token":"acc-1","expires_in":3600,"refresh_token":"ref-1"}"#,
                        )
                    } else {
                        (
                            "400 Bad Request",
                            r#"{"error":"invalid_grant","error_description":"Token has been revoked"}"#,
                        )
                    }
                } else if req.starts_with("GET /userinfo") {
                    (
                        "200 OK",
                        r#"{"sub":"google-sub-1","email":"u@example.com","name":"Tester","picture":"https://example.com/a.png"}"#,
                    )
                } else {
                    ("200 OK", "{}")
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
                    status = status,
                    len = body.len(),
                    body = body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                if req_idx >= 3 {
                    break;
                }
            }
        });

        let cred_store = Arc::new(MemoryCredStore::new());
        let auth = AuthManager::new_for_test(
            AuthEndpoints {
                auth_url: format!("{}/auth", base),
                token_url: format!("{}/token", base),
                userinfo_url: format!("{}/userinfo", base),
                revoke_url: format!("{}/revoke", base),
            },
            cred_store.clone(),
            OAuthClientConfig {
                client_id: "cid".to_string(),
                client_secret: "csec".to_string(),
            },
        );

        let profile = auth
            .start_login_with_timeout(
                |auth_url| {
                    let parsed = Url::parse(auth_url).unwrap();
                    let pairs: HashMap<String, String> = parsed
                        .query_pairs()
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    let redirect = pairs.get("redirect_uri").unwrap().clone();
                    let state = pairs.get("state").unwrap().clone();
                    tokio::spawn(async move {
                        let cb_url = format!("{}?code=mock-code&state={}", redirect, state);
                        let _ = reqwest::get(cb_url).await;
                    });
                    Ok(())
                },
                Duration::from_secs(5),
            )
            .await
            .unwrap();

        assert_eq!(profile.sub, "google-sub-1");
        assert_eq!(profile.email, "u@example.com");
        assert_eq!(cred_store.load().unwrap().unwrap().refresh_token, "ref-1");

        // Force refresh triggers invalid_grant and clears stored credentials
        let refresh_res = auth.get_valid_access_token(Some("google-sub-1"), true).await;
        assert!(matches!(refresh_res, Err(AuthError::InvalidGrant(_))));
        assert!(cred_store.load().unwrap().is_none());

        let _ = server_task.await;
    }

    #[test]
    fn test_parse_profile_from_id_token_variants() {
        let payload = URL_SAFE_NO_PAD.encode(
            r#"{"sub":"sub-123","email":"user@example.com","picture":"https://example.com/a.png"}"#,
        );
        let jwt = format!("eyJhbGciOiJSUzI1NiJ9.{}.sig", payload);
        let profile = parse_profile_from_id_token(&jwt).unwrap();
        assert_eq!(profile.sub, "sub-123");
        assert_eq!(profile.email, "user@example.com");
        assert_eq!(profile.name, "user@example.com");
        assert_eq!(
            profile.avatar_url.as_deref(),
            Some("https://example.com/a.png")
        );

        assert!(parse_profile_from_id_token("not-a-jwt").is_none());
        let empty_sub = URL_SAFE_NO_PAD.encode(r#"{"sub":"  ","email":"a@b.com"}"#);
        assert!(parse_profile_from_id_token(&format!("a.{}.c", empty_sub)).is_none());
    }

    #[tokio::test]
    async fn test_login_succeeds_from_id_token_when_userinfo_unreachable() {
        let mock_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = mock_listener.local_addr().unwrap();
        let base = format!("http://{}", mock_addr);

        let payload = URL_SAFE_NO_PAD.encode(
            r#"{"sub":"sub-idtok","email":"idtok@example.com","name":"ID Token User"}"#,
        );
        let id_token = format!("hdr.{}.sig", payload);
        let token_body = serde_json::json!({
            "access_token": "acc-idtok",
            "expires_in": 3600,
            "refresh_token": "ref-idtok",
            "id_token": id_token,
        })
        .to_string();

        let server_task = tokio::spawn(async move {
            if let Ok((mut stream, _)) = mock_listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    token_body.len(),
                    token_body
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let cred_store = Arc::new(MemoryCredStore::new());
        let auth = AuthManager::new_for_test(
            AuthEndpoints {
                auth_url: format!("{}/auth", base),
                token_url: format!("{}/token", base),
                // Closed port simulates unreachable openidconnect.googleapis.com
                userinfo_url: "http://127.0.0.1:1/userinfo".to_string(),
                revoke_url: format!("{}/revoke", base),
            },
            cred_store.clone(),
            OAuthClientConfig {
                client_id: "cid".to_string(),
                client_secret: "csec".to_string(),
            },
        );

        let profile = auth
            .start_login_with_timeout(
                |auth_url| {
                    let parsed = Url::parse(auth_url).unwrap();
                    let pairs: HashMap<String, String> = parsed
                        .query_pairs()
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    let redirect = pairs.get("redirect_uri").unwrap().clone();
                    let state = pairs.get("state").unwrap().clone();
                    tokio::spawn(async move {
                        let cb_url = format!("{}?code=mock-code&state={}", redirect, state);
                        let _ = reqwest::get(cb_url).await;
                    });
                    Ok(())
                },
                Duration::from_secs(5),
            )
            .await
            .unwrap();

        assert_eq!(profile.sub, "sub-idtok");
        assert_eq!(profile.email, "idtok@example.com");
        assert_eq!(profile.name, "ID Token User");
        assert_eq!(cred_store.load().unwrap().unwrap().refresh_token, "ref-idtok");

        let _ = server_task.await;
    }
}
