//! 运行期配置。
//!
//! 全部来自环境变量（#13 的清单）。**启动时缺失即报错**——跑到一半才 500
//! 是最难查的一类故障。

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OssSettings {
    pub bucket: String,
    /// 形如 `https://media-home-storage.oss-cn-chengdu.aliyuncs.com`。
    pub endpoint: String,
    pub region: String,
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

    if !missing.is_empty() {
        debug_assert_eq!(missing.len(), REQUIRED.len().min(missing.len()));
        return Err(ConfigError { missing });
    }

    Ok(AppConfig {
        oss: OssSettings {
            bucket: bucket.expect("已确认存在"),
            endpoint: endpoint.expect("已确认存在"),
            region: region.expect("已确认存在"),
        },
        secrets: Secrets {
            access_key_id: access_key_id.expect("已确认存在"),
            access_key_secret: access_key_secret.expect("已确认存在"),
            cdn_auth_key: cdn_auth_key.expect("已确认存在"),
        },
        media_host,
    })
}

/// 测试与离线开发用的配置。**不能用于连真环境**。
pub fn for_tests() -> AppConfig {
    AppConfig {
        oss: OssSettings {
            bucket: "media-home-storage".to_owned(),
            endpoint: "https://media-home-storage.oss-cn-chengdu.aliyuncs.com".to_owned(),
            region: "cn-chengdu".to_owned(),
        },
        secrets: Secrets {
            access_key_id: "LTAIEXAMPLEACCESSKEY".to_owned(),
            access_key_secret: "example-secret".to_owned(),
            cdn_auth_key: "example-cdn-key".to_owned(),
        },
        media_host: "media-home-storage.beargod.cool".to_owned(),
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
