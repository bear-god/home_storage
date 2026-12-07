//! 签名：本项目唯一自写的密码学代码。
//!
//! - [`v4`]：OSS V4 的三个原语（派生密钥、待签名字符串、签名）
//! - [`policy`]：PostObject 的 V4 policy 与表单字段
//! - [`cdn`]：媒体域名的 Type A 鉴权 URL
//!
//! 依据 ADR-0001 / ADR-0002 / ADR-0005 与票据 #2、#3、#18。

pub mod cdn;
pub mod policy;
pub mod request;
pub mod v4;
