//! 运行期配置。
//!
//! 非敏感配置来自 TOML 配置文件（默认 [`DEFAULT_CONFIG_PATH`]，可用 `--config` 指定）；
//! 密钥只从环境变量读取：
//! - `HS_OSS_ACCESS_KEY_ID`
//! - `HS_OSS_ACCESS_KEY_SECRET`
//! - `HS_CDN_AUTH_KEY`
//!
//! 启动或 `config check` 时一次性校验并报告所有问题，避免跑到一半才失败。

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 默认配置文件位置（宿主机与容器内的统一约定）。
pub const DEFAULT_CONFIG_PATH: &str = "/etc/home-storage/config.toml";
/// 默认监听地址（`server.bind` 的默认值）。
pub const DEFAULT_BIND: &str = "0.0.0.0:8080";
/// 默认数据目录；相对路径按进程当前工作目录解析。
pub const DEFAULT_DATA_DIR: &str = "data";
/// 默认 tracing 日志过滤表达式（`tracing_subscriber::EnvFilter` 语法）。
pub const DEFAULT_LOG_LEVEL: &str = "info";
/// 默认媒体域名：不带 scheme 的裸主机名，用于拼 CDN 签名 URL。
pub const DEFAULT_MEDIA_HOST: &str = "media-home-storage.beargod.cool";
/// 默认前端 Origin：不带结尾斜杠，用于 API 的 CORS 白名单。
pub const DEFAULT_WEB_ORIGIN: &str = "https://hs.beargod.cool";
/// 默认阿里云 STS endpoint（`[sts]` 未写 `endpoint` 时使用）。
pub const DEFAULT_STS_ENDPOINT: &str = "https://sts.aliyuncs.com";
/// 默认 STS AssumeRole 会话名（`[sts]` 未写 `session_name` 时使用）。
pub const DEFAULT_STS_SESSION_NAME: &str = "home-storage";

/// 只能通过环境变量提供的敏感信息。
pub const SECRET_ENV_NAMES: [&str; 3] = [
    "HS_OSS_ACCESS_KEY_ID",
    "HS_OSS_ACCESS_KEY_SECRET",
    "HS_CDN_AUTH_KEY",
];

/// 配置文件里的 `[server]` 段（未写出的字段使用默认值）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServerFileConfig {
    /// 监听地址，例如 `0.0.0.0:8080`。
    pub bind: String,
    /// SQLite 与临时快照目录。
    pub data_dir: String,
    /// tracing 日志过滤表达式，例如 `info`、`debug`。
    pub log_level: String,
}

impl Default for ServerFileConfig {
    fn default() -> Self {
        Self {
            bind: DEFAULT_BIND.to_owned(),
            data_dir: DEFAULT_DATA_DIR.to_owned(),
            log_level: DEFAULT_LOG_LEVEL.to_owned(),
        }
    }
}

/// 配置文件里的 `[oss]` 段。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OssFileConfig {
    /// OSS 存储桶名（不能为空、不能含空白）。
    pub bucket: String,
    /// 给浏览器直传用的桶域名，形如 `https://<bucket>.oss-<region>.aliyuncs.com`。
    pub endpoint: String,
    /// 标准地域 ID，例如 `cn-chengdu`。
    pub region: String,
    /// 服务端调用 OSS REST API 的区域级 endpoint（形如 `https://oss-cn-chengdu.aliyuncs.com`）；
    /// 不写时由 `region` 推导为 `https://oss-<region>.aliyuncs.com`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_endpoint: Option<String>,
}

/// 配置文件里的 `[media]` 段。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct MediaFileConfig {
    /// 拼媒体签名 URL 的裸主机名（不带 scheme、路径或空白）。
    pub host: String,
}

impl Default for MediaFileConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_MEDIA_HOST.to_owned(),
        }
    }
}

/// 配置文件里的 `[http]` 段。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct HttpFileConfig {
    /// 前端站点 Origin（如 `https://hs.beargod.cool`；结尾斜杠会被去掉，不允许带路径），用于 API 的 CORS 白名单。
    pub web_origin: String,
}

impl Default for HttpFileConfig {
    fn default() -> Self {
        Self {
            web_origin: DEFAULT_WEB_ORIGIN.to_owned(),
        }
    }
}

/// 配置文件里的 `[sts]` 段（可选；整段不存在时禁用分片上传）。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StsFileConfig {
    /// 要扮演的 RAM 角色 ARN，形如 `acs:ram::<账号ID>:role/home-storage-uploader`；写了 `[sts]` 段就不能为空。
    pub role_arn: String,
    /// STS 服务 endpoint；不写时用 [`DEFAULT_STS_ENDPOINT`]。
    #[serde(default = "default_sts_endpoint")]
    pub endpoint: String,
    /// AssumeRole 会话名；不写时用 [`DEFAULT_STS_SESSION_NAME`]。
    #[serde(default = "default_sts_session_name")]
    pub session_name: String,
}

fn default_sts_endpoint() -> String {
    DEFAULT_STS_ENDPOINT.to_owned()
}

fn default_sts_session_name() -> String {
    DEFAULT_STS_SESSION_NAME.to_owned()
}

/// TOML 配置文件结构。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    /// `[server]` 段；整段缺失时按默认值。
    #[serde(default)]
    pub server: ServerFileConfig,
    /// `[oss]` 段；必需。
    pub oss: OssFileConfig,
    /// `[media]` 段；整段缺失时按默认值。
    #[serde(default)]
    pub media: MediaFileConfig,
    /// `[http]` 段；整段缺失时按默认值。
    #[serde(default)]
    pub http: HttpFileConfig,
    /// `[sts]` 段；`None` 表示禁用分片上传。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sts: Option<StsFileConfig>,
}

/// 默认配置文件的文本内容（`config init` 生成它）。
pub fn default_config_toml() -> &'static str {
    r#"# home_storage 服务端配置文件。
#
# 敏感信息只通过环境变量提供，不写进本文件：
#   HS_OSS_ACCESS_KEY_ID
#   HS_OSS_ACCESS_KEY_SECRET
#   HS_CDN_AUTH_KEY
#
# 校验本文件与必需的环境变量：
#   home_storage --config /etc/home-storage/config.toml config check
# 重新生成默认配置（覆盖已有文件）：
#   home_storage --config /etc/home-storage/config.toml config init --force
# 同时生成环境变量模板：
#   home_storage --config /etc/home-storage/config.toml config init --env /etc/home-storage/home-storage.env

[server]
bind = "0.0.0.0:8080"
data_dir = "data"
log_level = "info"

[oss]
bucket = ""
endpoint = ""
api_endpoint = ""
region = ""

[media]
host = ""

[http]
web_origin = ""

# STS 可选：需要 >100 MiB 分片上传时取消下面整段注释并填入角色 ARN。
# [sts]
# role_arn = ""
# endpoint = ""
# session_name = ""
"#
}

/// 默认环境变量模板的文本内容（`config init --env` 生成它）。
pub fn default_env_file() -> String {
    let mut text = String::from(
        "# home_storage 敏感环境变量模板。\n\
         # 敏感信息只通过环境变量提供，不写进配置文件；**这个文件绝不进仓库**。\n\
         #\n\
         # 以下三项为必填，空值或缺失会在启动 / `config check` 时明确报错。\n\n",
    );
    for name in SECRET_ENV_NAMES {
        text.push_str(name);
        text.push_str("=\n");
    }
    text.push_str(
        "\n# 可选：仅在首次启动创建 root 账号时使用，创建后可删除本行。\n\
         # HS_ROOT_PASSWORD=\n",
    );
    text
}

/// 校验后的 OSS 参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OssSettings {
    /// OSS 存储桶名。
    pub bucket: String,
    /// 形如 `https://media-home-storage.oss-cn-chengdu.aliyuncs.com`——给浏览器直传用。
    pub endpoint: String,
    /// 区域级地址，服务端调用 OSS REST API 时把 bucket 拼到主机名前组成虚拟主机风格 URL。
    pub api_endpoint: String,
    /// OSS 标准地域 ID，例如 `cn-chengdu`；`api_endpoint` 未配置时由它推导默认值。
    pub region: String,
}

/// 校验后的 STS 参数；外层 `Option` 为 `None` 表示禁用分片上传。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StsSettings {
    /// STS 服务 endpoint。
    pub endpoint: String,
    /// 要扮演的 RAM 角色 ARN。
    pub role_arn: String,
    /// AssumeRole 会话名。
    pub session_name: String,
}

/// 带密钥的配置。`Debug` 手工实现并对密钥做遮蔽，
/// 免得哪天 `tracing` 一行 `?config` 就把 AccessKey 打进日志。
#[derive(Clone, PartialEq, Eq)]
pub struct Secrets {
    /// OSS AccessKey ID（来源 `HS_OSS_ACCESS_KEY_ID`）；`Debug` 只保留前 4 位。
    pub access_key_id: String,
    /// OSS AccessKey Secret（来源 `HS_OSS_ACCESS_KEY_SECRET`）；`Debug` 完全遮蔽。
    pub access_key_secret: String,
    /// CDN Type A 鉴权主密钥（来源 `HS_CDN_AUTH_KEY`）；`Debug` 完全遮蔽。
    pub cdn_auth_key: String,
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("access_key_id", &redact(&self.access_key_id))
            .field("access_key_secret", &"<redacted>")
            .field("cdn_auth_key", &"<redacted>")
            .finish()
    }
}

fn redact(value: &str) -> String {
    let visible: String = value.chars().take(4).collect();
    format!("{visible}****")
}

/// 可以来自配置文件、也可被命令行覆盖的运行参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSettings {
    /// 监听地址（文件里写字符串，解析为 `SocketAddr`）。
    pub bind: SocketAddr,
    /// SQLite 数据库与备份临时快照所在的目录。
    pub data_dir: PathBuf,
    /// tracing 日志过滤表达式；已通过 `EnvFilter` 校验。
    pub log_level: String,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            bind: DEFAULT_BIND
                .parse()
                .expect("default bind address must be valid"),
            data_dir: PathBuf::from(DEFAULT_DATA_DIR),
            log_level: DEFAULT_LOG_LEVEL.to_owned(),
        }
    }
}

/// 不含密钥的配置（来自配置文件 + 命令行覆盖）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseConfig {
    /// 监听、数据目录与日志设置。
    pub server: ServerSettings,
    /// OSS 参数。
    pub oss: OssSettings,
    /// 媒体域名（裸主机名），用于拼 CDN 签名 URL。
    pub media_host: String,
    /// 前端站点 Origin（精确值，不带结尾斜杠），用于 API 的 CORS 白名单。
    pub web_origin: String,
    /// `None` 表示禁用分片上传（≤100 MiB 的单请求上传仍可用）。
    pub sts: Option<StsSettings>,
}

/// 完整运行配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    /// 监听、数据目录与日志设置。
    pub server: ServerSettings,
    /// OSS 参数。
    pub oss: OssSettings,
    /// 环境变量里的密钥。
    pub secrets: Secrets,
    /// 媒体域名，用于拼 CDN 签名 URL。
    pub media_host: String,
    /// 前端站点 Origin（精确值，不带结尾斜杠），用于 API 的 CORS 白名单。
    pub web_origin: String,
    /// 没有配置 STS 时，分片上传不可用（≤100 MiB 的路径仍可用）。
    pub sts: Option<StsSettings>,
}

/// 命令行对易变运行参数的覆盖。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// 覆盖 `server.bind`；设置后配置文件里的 `server.bind` 不再校验。
    pub bind: Option<SocketAddr>,
    /// 覆盖 `server.data_dir`；设置后配置文件里的 `server.data_dir` 不再校验。
    pub data_dir: Option<PathBuf>,
    /// 覆盖 `server.log_level`；覆盖值仍会校验为合法日志过滤表达式。
    pub log_level: Option<String>,
}

/// 配置校验失败；`problems` 累加一次加载中发现的全部问题，而不是遇错即停。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// 本次加载发现的全部配置问题；不应为空。
    pub problems: Vec<String>,
}

impl ConfigError {
    /// 用单条问题构造；多条问题由加载器直接填 `problems`。
    pub fn new(problem: impl Into<String>) -> Self {
        Self {
            problems: vec![problem.into()],
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.problems.len() == 1 {
            return write!(f, "{}", self.problems[0]);
        }
        write!(f, "found {} config problems:", self.problems.len())?;
        for problem in &self.problems {
            write!(f, "\n- {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

/// 配置文件路径：显式指定优先，否则用默认位置。
pub fn resolve_config_path(explicit: Option<&Path>) -> PathBuf {
    explicit.map_or_else(|| PathBuf::from(DEFAULT_CONFIG_PATH), Path::to_path_buf)
}

/// 读取并校验配置文件（不含密钥），再应用命令行覆盖。
///
/// # Errors
///
/// 配置文件不可读、TOML 非法或字段校验失败时返回 [`ConfigError`]；字段校验会汇总全部问题。
pub fn load_base_config(path: &Path, overrides: &Overrides) -> Result<BaseConfig, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        ConfigError::new(format!(
            "failed to read config file ({}): {error}",
            path.display()
        ))
    })?;
    let file: FileConfig = toml::from_str(&text).map_err(|error| {
        ConfigError::new(format!(
            "failed to parse config file ({}): {error}",
            path.display()
        ))
    })?;
    resolve_file_config(file, overrides)
}

/// 读取完整配置：配置文件 + 命令行覆盖 + 环境变量里的密钥。
///
/// 配置文件问题与环境变量问题会一起报告。
///
/// # Errors
///
/// 配置文件不可读、TOML 非法、字段校验失败，或任一必需环境变量缺失/为空白时返回 [`ConfigError`]，
/// 且一次性列出全部问题。
pub fn load_app_config(path: &Path, overrides: &Overrides) -> Result<AppConfig, ConfigError> {
    let base = load_base_config(path, overrides);
    let secrets = secrets_from_env();

    let mut problems = Vec::new();
    let base = match base {
        Ok(config) => Some(config),
        Err(error) => {
            problems.extend(error.problems);
            None
        }
    };
    let secrets = match secrets {
        Ok(secrets) => Some(secrets),
        Err(error) => {
            problems.extend(error.problems);
            None
        }
    };

    if !problems.is_empty() {
        return Err(ConfigError { problems });
    }

    let BaseConfig {
        server,
        oss,
        media_host,
        web_origin,
        sts,
    } = base.expect("checked above");
    Ok(AppConfig {
        server,
        oss,
        secrets: secrets.expect("checked above"),
        media_host,
        web_origin,
        sts,
    })
}

/// 从环境变量读取敏感信息。缺失项一次性全部报出来。
///
/// # Errors
///
/// 任一必需环境变量缺失或 `trim` 后为空时返回 [`ConfigError`]，消息中列出全部缺失变量名。
pub fn secrets_from_env() -> Result<Secrets, ConfigError> {
    secrets_from(|name| std::env::var(name).ok())
}

fn secrets_from(lookup: impl Fn(&str) -> Option<String>) -> Result<Secrets, ConfigError> {
    let mut missing = Vec::new();
    let mut read = |name: &str| match lookup(name) {
        Some(value) if !value.trim().is_empty() => Some(value),
        _ => {
            missing.push(name.to_owned());
            None
        }
    };

    let access_key_id = read("HS_OSS_ACCESS_KEY_ID");
    let access_key_secret = read("HS_OSS_ACCESS_KEY_SECRET");
    let cdn_auth_key = read("HS_CDN_AUTH_KEY");

    if !missing.is_empty() {
        return Err(ConfigError::new(format!(
            "missing required environment variables: {}",
            missing.join(", ")
        )));
    }

    Ok(Secrets {
        access_key_id: access_key_id.expect("checked above"),
        access_key_secret: access_key_secret.expect("checked above"),
        cdn_auth_key: cdn_auth_key.expect("checked above"),
    })
}

fn resolve_file_config(file: FileConfig, overrides: &Overrides) -> Result<BaseConfig, ConfigError> {
    let mut problems = Vec::new();

    let bind_value = file.server.bind.trim();
    let bind = if let Some(bind) = overrides.bind {
        Some(bind)
    } else {
        match bind_value.parse::<SocketAddr>() {
            Ok(addr) => Some(addr),
            Err(_) => {
                problems.push(format!(
                    "server.bind is not a valid listen address (e.g. 0.0.0.0:8080): {bind_value}"
                ));
                None
            }
        }
    };

    let data_dir = if let Some(path) = &overrides.data_dir {
        if path.as_os_str().is_empty() {
            problems.push("server.data_dir (command-line override) must not be empty".to_owned());
            None
        } else {
            Some(path.clone())
        }
    } else {
        let value = file.server.data_dir.trim();
        if value.is_empty() {
            problems.push("server.data_dir must not be empty".to_owned());
            None
        } else {
            Some(PathBuf::from(value))
        }
    };

    let log_level = overrides
        .log_level
        .clone()
        .unwrap_or_else(|| file.server.log_level.clone());
    let log_level = log_level.trim().to_owned();
    validate_log_level(&log_level, &mut problems);

    let bucket = file.oss.bucket.trim().to_owned();
    if bucket.is_empty() {
        problems.push("oss.bucket must not be empty".to_owned());
    } else if bucket.chars().any(char::is_whitespace) {
        problems.push(format!("oss.bucket must not contain whitespace: {bucket}"));
    }

    let endpoint = file.oss.endpoint.trim().to_owned();
    validate_http_url("oss.endpoint", &endpoint, &mut problems);

    let region = file.oss.region.trim().to_owned();
    if region.is_empty() {
        problems.push("oss.region must not be empty".to_owned());
    } else if region.chars().any(char::is_whitespace) {
        problems.push(format!("oss.region must not contain whitespace: {region}"));
    }

    let api_endpoint = match file.oss.api_endpoint.as_deref() {
        Some(raw) => {
            let value = raw.trim().to_owned();
            validate_http_url("oss.api_endpoint", &value, &mut problems);
            value
        }
        None => {
            if region.is_empty() {
                String::new()
            } else {
                format!("https://oss-{region}.aliyuncs.com")
            }
        }
    };

    let media_host = file.media.host.trim().to_owned();
    if media_host.is_empty() {
        problems.push("media.host must not be empty".to_owned());
    } else if media_host.contains("://")
        || media_host.contains('/')
        || media_host.chars().any(char::is_whitespace)
    {
        problems.push(format!(
            "media.host must be a bare hostname (no scheme, path, or whitespace): {media_host}"
        ));
    }

    let web_origin = file.http.web_origin.trim().trim_end_matches('/').to_owned();
    validate_http_url("http.web_origin", &web_origin, &mut problems);
    if let Some((_, rest)) = web_origin.split_once("://") {
        if rest.contains('/') {
            problems.push(format!(
                "http.web_origin must not contain a path (use scheme://host[:port] only): {web_origin}"
            ));
        }
    }
    if axum::http::HeaderValue::from_str(&web_origin).is_err() {
        problems.push(format!(
            "http.web_origin is not a valid origin: {web_origin}"
        ));
    }

    let sts = file.sts.map(|sts| {
        let role_arn = sts.role_arn.trim().to_owned();
        if role_arn.is_empty() {
            problems.push(
                "sts.role_arn must not be empty; remove the whole [sts] section if multipart upload is not needed"
                    .to_owned(),
            );
        }
        let endpoint = sts.endpoint.trim().to_owned();
        validate_http_url("sts.endpoint", &endpoint, &mut problems);
        let session_name = sts.session_name.trim().to_owned();
        if session_name.is_empty() {
            problems.push("sts.session_name must not be empty".to_owned());
        }
        StsSettings {
            endpoint,
            role_arn,
            session_name,
        }
    });

    if !problems.is_empty() {
        return Err(ConfigError { problems });
    }

    Ok(BaseConfig {
        server: ServerSettings {
            bind: bind.expect("checked above"),
            data_dir: data_dir.expect("checked above"),
            log_level,
        },
        oss: OssSettings {
            bucket,
            endpoint,
            api_endpoint,
            region,
        },
        media_host,
        web_origin,
        sts,
    })
}

fn validate_log_level(value: &str, problems: &mut Vec<String>) {
    if value.is_empty() {
        problems.push("server.log_level must not be empty".to_owned());
        return;
    }
    if let Err(error) = tracing_subscriber::EnvFilter::try_new(value) {
        problems.push(format!(
            "server.log_level is not a valid log filter expression: {error}"
        ));
    }
}

fn validate_http_url(field: &str, value: &str, problems: &mut Vec<String>) {
    if value.is_empty() {
        problems.push(format!("{field} must not be empty"));
        return;
    }
    if value.chars().any(char::is_whitespace) {
        problems.push(format!("{field} must not contain whitespace: {value}"));
        return;
    }
    let Some((scheme, rest)) = value.split_once("://") else {
        problems.push(format!(
            "{field} must start with http:// or https://: {value}"
        ));
        return;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        problems.push(format!(
            "{field} must start with http:// or https://: {value}"
        ));
        return;
    }
    if rest.trim_matches('/').is_empty() {
        problems.push(format!("{field} is missing a host name: {value}"));
    }
}

/// 测试与离线开发用的配置。**不能用于连真环境**。
pub fn for_tests() -> AppConfig {
    AppConfig {
        server: ServerSettings::default(),
        oss: OssSettings {
            bucket: "media-home-storage".to_owned(),
            endpoint: "https://media-home-storage.oss-cn-chengdu.aliyuncs.com".to_owned(),
            api_endpoint: "https://oss-cn-chengdu.aliyuncs.com".to_owned(),
            region: "cn-chengdu".to_owned(),
        },
        secrets: Secrets {
            access_key_id: "LTAIEXAMPLEACCESSKEY".to_owned(),
            access_key_secret: "example-secret".to_owned(),
            cdn_auth_key: "example-cdn-key".to_owned(),
        },
        media_host: "media-home-storage.beargod.cool".to_owned(),
        web_origin: "https://hs.beargod.cool".to_owned(),
        sts: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hs-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir.join("config.toml")
    }

    fn parse_file(text: &str) -> FileConfig {
        toml::from_str(text).expect("TOML should parse")
    }

    #[test]
    fn default_env_template_lists_every_secret() {
        let text = default_env_file();
        for name in SECRET_ENV_NAMES {
            let line = format!("{name}=");
            assert!(
                text.lines().any(|candidate| candidate == line),
                "missing {line}: {text}"
            );
        }
        assert!(text.contains("# HS_ROOT_PASSWORD="), "{text}");
    }

    fn valid_config_file() -> FileConfig {
        let mut file = parse_file(default_config_toml());
        file.oss = OssFileConfig {
            bucket: "media-home-storage".to_owned(),
            endpoint: "https://media-home-storage.oss-cn-chengdu.aliyuncs.com".to_owned(),
            region: "cn-chengdu".to_owned(),
            api_endpoint: Some("https://oss-cn-chengdu.aliyuncs.com".to_owned()),
        };
        file.media.host = DEFAULT_MEDIA_HOST.to_owned();
        file.http.web_origin = DEFAULT_WEB_ORIGIN.to_owned();
        file
    }

    #[test]
    fn debug_redacts_secrets() {
        let config = for_tests();
        let rendered = format!("{:?}", config.secrets);
        assert!(!rendered.contains("example-secret"), "{rendered}");
        assert!(!rendered.contains("example-cdn-key"), "{rendered}");
        assert!(rendered.contains("LTAI****"), "{rendered}");
    }

    #[test]
    fn default_template_parses_with_empty_placeholders() {
        let file = parse_file(default_config_toml());
        assert_eq!(file.server, ServerFileConfig::default());
        assert_eq!(file.oss.bucket, "");
        assert_eq!(file.oss.endpoint, "");
        assert_eq!(file.oss.api_endpoint.as_deref(), Some(""));
        assert_eq!(file.oss.region, "");
        assert_eq!(file.media.host, "");
        assert_eq!(file.http.web_origin, "");
        assert!(file.sts.is_none());

        let error = resolve_file_config(file, &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        for field in [
            "oss.bucket",
            "oss.endpoint",
            "oss.api_endpoint",
            "oss.region",
            "media.host",
            "http.web_origin",
        ] {
            assert!(rendered.contains(field), "missing {field}: {rendered}");
        }
    }

    #[test]
    fn overrides_replace_file_values() {
        let file = valid_config_file();
        let overrides = Overrides {
            bind: Some("127.0.0.1:18080".parse().unwrap()),
            data_dir: Some(PathBuf::from("/tmp/home-storage")),
            log_level: Some("debug".to_owned()),
        };
        let base =
            resolve_file_config(file, &overrides).expect("overridden config should be valid");

        assert_eq!(base.server.bind, "127.0.0.1:18080".parse().unwrap());
        assert_eq!(base.server.data_dir, PathBuf::from("/tmp/home-storage"));
        assert_eq!(base.server.log_level, "debug");
    }

    #[test]
    fn api_endpoint_is_derived_from_region_when_missing() {
        let file: FileConfig = toml::from_str(
            r#"
[oss]
bucket = "b"
endpoint = "https://b.oss-cn-chengdu.aliyuncs.com"
region = "cn-chengdu"
"#,
        )
        .unwrap();
        let base = resolve_file_config(file, &Overrides::default()).unwrap();
        assert_eq!(base.oss.api_endpoint, "https://oss-cn-chengdu.aliyuncs.com");
    }

    #[test]
    fn web_origin_trailing_slash_is_trimmed() {
        let mut file = valid_config_file();
        file.http.web_origin = "https://hs.beargod.cool/".to_owned();
        let base = resolve_file_config(file, &Overrides::default()).unwrap();
        assert_eq!(base.web_origin, "https://hs.beargod.cool");
    }

    #[test]
    fn sts_section_is_optional_but_validated_when_present() {
        let mut file = valid_config_file();
        file.sts = Some(StsFileConfig {
            role_arn: "acs:ram::123:role/home-storage-uploader".to_owned(),
            endpoint: DEFAULT_STS_ENDPOINT.to_owned(),
            session_name: DEFAULT_STS_SESSION_NAME.to_owned(),
        });
        let base = resolve_file_config(file.clone(), &Overrides::default()).unwrap();
        let sts = base.sts.expect("STS config should be parsed");
        assert_eq!(sts.role_arn, "acs:ram::123:role/home-storage-uploader");
        assert_eq!(sts.endpoint, DEFAULT_STS_ENDPOINT);
        assert_eq!(sts.session_name, DEFAULT_STS_SESSION_NAME);

        file.sts = Some(StsFileConfig {
            role_arn: "  ".to_owned(),
            endpoint: DEFAULT_STS_ENDPOINT.to_owned(),
            session_name: DEFAULT_STS_SESSION_NAME.to_owned(),
        });
        let error = resolve_file_config(file, &Overrides::default()).unwrap_err();
        assert!(error.to_string().contains("sts.role_arn"), "{error}");
    }

    #[test]
    fn reports_all_invalid_values_together() {
        let file = parse_file(
            r#"
[server]
bind = "not-an-addr"
data_dir = "  "
log_level = "server=verbose"

[oss]
bucket = ""
endpoint = "ftp://example"
region = "  "

[media]
host = "https://media.example/path"

[http]
web_origin = "hs.beargod.cool"

[sts]
role_arn = ""
endpoint = ""
session_name = ""
"#,
        );

        let error = resolve_file_config(file, &Overrides::default()).unwrap_err();
        let rendered = error.to_string();
        for field in [
            "server.bind",
            "server.data_dir",
            "server.log_level",
            "oss.bucket",
            "oss.endpoint",
            "oss.region",
            "media.host",
            "http.web_origin",
            "sts.role_arn",
            "sts.endpoint",
            "sts.session_name",
        ] {
            assert!(rendered.contains(field), "missing {field}: {rendered}");
        }
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let error = toml::from_str::<FileConfig>(
            r#"
[server]
bind = "0.0.0.0:8080"
unknown_field = "x"

[oss]
bucket = "b"
endpoint = "https://b.oss-cn-chengdu.aliyuncs.com"
region = "cn-chengdu"
"#,
        )
        .unwrap_err();
        assert!(error.to_string().contains("unknown_field"), "{error}");
    }

    #[test]
    fn missing_file_is_reported() {
        let path = std::env::temp_dir().join(format!(
            "hs-config-does-not-exist-{}.toml",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let error = load_base_config(&path, &Overrides::default()).unwrap_err();
        assert!(
            error.to_string().contains("failed to read config file"),
            "{error}"
        );
    }

    #[test]
    fn load_base_config_reads_a_file() {
        let path = temp_config_path("load");
        std::fs::write(&path, toml::to_string(&valid_config_file()).unwrap()).unwrap();

        let base = load_base_config(&path, &Overrides::default()).unwrap();
        assert_eq!(base.oss.bucket, "media-home-storage");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn secrets_missing_lists_all_names() {
        let error = secrets_from(|_| None).unwrap_err();
        let rendered = error.to_string();
        assert!(
            rendered.contains("missing required environment variables"),
            "{rendered}"
        );
        for name in SECRET_ENV_NAMES {
            assert!(rendered.contains(name), "missing {name}: {rendered}");
        }
    }

    #[test]
    fn secrets_blank_counts_as_missing() {
        let error = secrets_from(|_| Some("   ".to_owned())).unwrap_err();
        let rendered = error.to_string();
        for name in SECRET_ENV_NAMES {
            assert!(rendered.contains(name), "missing {name}: {rendered}");
        }
    }

    #[test]
    fn secrets_are_read_from_lookup() {
        let secrets = secrets_from(|name| match name {
            "HS_OSS_ACCESS_KEY_ID" => Some("LTAIEXAMPLE".to_owned()),
            "HS_OSS_ACCESS_KEY_SECRET" => Some("secret".to_owned()),
            "HS_CDN_AUTH_KEY" => Some("cdn-key".to_owned()),
            _ => None,
        })
        .unwrap();
        assert_eq!(secrets.access_key_id, "LTAIEXAMPLE");
        assert_eq!(secrets.access_key_secret, "secret");
        assert_eq!(secrets.cdn_auth_key, "cdn-key");
    }
}
