//! 运行期配置。
//!
//! 全部来自环境变量（#13 的清单）。**启动时缺失即报错**——跑到一半才 500
//! 是最难查的一类故障。

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OssSettings {
    pub bucket: String,
    /// 形如 `https://media-home-storage.oss-cn-chengdu.aliyuncs.com`——给浏览器直传用。
    pub endpoint: String,
    /// 区域级地址，服务端调用 OSS REST API 用（path-style）。
    pub api_endpoint: String,
    pub region: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StsSettings {
    pub endpoint: String,
    pub role_arn: String,
    pub session_name: String,
}

/// 带密钥的配置。`Debug` 手工实现并对密钥做遮蔽，
/// 免得哪天 `tracing` 一行 `?config` 就把 AccessKey 打进日志。
#[derive(Clone, PartialEq, Eq)]
pub struct Secrets {
    pub access_key_id: String,
    pub access_key_secret: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub oss: OssSettings,
    pub secrets: Secrets,
    /// 媒体域名，用于拼 CDN 签名 URL。
    pub media_host: String,
    /// 前端站点 Origin（精确值，不带结尾斜杠），用于 API 的 CORS 白名单。
    pub web_origin: String,
    /// 没有配置 STS 时，分片上传不可用（≤100 MiB 的路径仍可用）。
    pub sts: Option<StsSettings>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub missing: Vec<String>,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "缺少必需的环境变量：{}", self.missing.join(", "))
    }
}

impl std::error::Error for ConfigError {}

const REQUIRED: [&str; 6] = [
    "HS_OSS_BUCKET",
    "HS_OSS_ENDPOINT",
    "HS_OSS_REGION",
    "HS_OSS_ACCESS_KEY_ID",
    "HS_OSS_ACCESS_KEY_SECRET",
    "HS_CDN_AUTH_KEY",
];

/// 必需变量的名字，供启动日志与 runbook 引用。
pub fn required_variables() -> &'static [&'static str] {
    &REQUIRED
}

/// 从环境变量读配置；缺失项一次性全部报出来，而不是一个个试。
pub fn from_env() -> Result<AppConfig, ConfigError> {
    let mut missing = Vec::new();
    let mut read = |name: &str| match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Some(value),
        _ => {
            missing.push(name.to_owned());
            None
        }
    };

    let bucket = read("HS_OSS_BUCKET");
    let endpoint = read("HS_OSS_ENDPOINT");
    let region = read("HS_OSS_REGION");
    let access_key_id = read("HS_OSS_ACCESS_KEY_ID");
    let access_key_secret = read("HS_OSS_ACCESS_KEY_SECRET");
    let cdn_auth_key = read("HS_CDN_AUTH_KEY");
    let media_host =
        std::env::var("HS_MEDIA_HOST").unwrap_or_else(|_| "media-home-storage.beargod.cool".into());
    let web_origin = std::env::var("HS_WEB_ORIGIN")
        .unwrap_or_else(|_| "https://hs.beargod.cool".into())
        .trim_end_matches('/')
        .to_owned();

    if !missing.is_empty() {
        return Err(ConfigError { missing });
    }

    let region = region.expect("已确认存在");
    let api_endpoint = std::env::var("HS_OSS_API_ENDPOINT")
        .unwrap_or_else(|_| format!("https://oss-{region}.aliyuncs.com"));

    // STS 是可选的：没有它，分片上传不可用，但其余功能照常。
    let sts = std::env::var("HS_STS_ROLE_ARN")
        .ok()
        .map(|role_arn| StsSettings {
            endpoint: std::env::var("HS_STS_ENDPOINT")
                .unwrap_or_else(|_| "https://sts.aliyuncs.com".to_owned()),
            role_arn,
            session_name: std::env::var("HS_STS_SESSION_NAME")
                .unwrap_or_else(|_| "home-storage".to_owned()),
        });

    Ok(AppConfig {
        oss: OssSettings {
            bucket: bucket.expect("已确认存在"),
            endpoint: endpoint.expect("已确认存在"),
            api_endpoint,
            region,
        },
        secrets: Secrets {
            access_key_id: access_key_id.expect("已确认存在"),
            access_key_secret: access_key_secret.expect("已确认存在"),
            cdn_auth_key: cdn_auth_key.expect("已确认存在"),
        },
        media_host,
        web_origin,
        sts,
    })
}

/// 测试与离线开发用的配置。**不能用于连真环境**。
pub fn for_tests() -> AppConfig {
    AppConfig {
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

    #[test]
    fn debug_redacts_secrets() {
        let config = for_tests();
        let rendered = format!("{:?}", config.secrets);
        assert!(!rendered.contains("example-secret"), "{rendered}");
        assert!(!rendered.contains("example-cdn-key"), "{rendered}");
        assert!(rendered.contains("LTAI****"), "{rendered}");
    }

    #[test]
    fn missing_variables_are_listed_together() {
        // 环境变量在测试进程里是共享的，这里只验证结构，不去改真实环境。
        let error = ConfigError {
            missing: vec!["HS_OSS_BUCKET".into(), "HS_CDN_AUTH_KEY".into()],
        };
        let message = error.to_string();
        assert!(message.contains("HS_OSS_BUCKET"));
        assert!(message.contains("HS_CDN_AUTH_KEY"));
    }
}
