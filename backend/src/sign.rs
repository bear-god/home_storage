//! 签名：本项目唯一自写的密码学代码。
//!
//! - [`v4`]：OSS V4 的三个原语（派生密钥、待签名字符串、签名）
//! - [`policy`]：PostObject 的 V4 policy 与表单字段
//! - [`request`]：V4 请求签名（Header 形式）
//! - [`cdn`]：媒体域名的 Type A 鉴权 URL
//!
//! 背景：上传由浏览器直传 OSS、后端只签票据（票据 #2）；媒体读取走 CDN Type A
//! 鉴权 URL，媒体子域由 ESA 边缘函数完成校验。相关票据：#2、#3、#18。

pub mod cdn;
pub mod policy;
pub mod request;
pub mod v4;
