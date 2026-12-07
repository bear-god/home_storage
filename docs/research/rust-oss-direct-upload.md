# Rust 侧阿里云 OSS 直传：事实梳理与选型建议

> 对应 issue：<https://github.com/bear-god/home_storage/issues/6>
> 调研日期：2026-12-07 · 仓库内首份 `docs/research/` 文档（此前无私仓惯例可循）
> 范围：只回答事实与选型依据，**不含实现代码**；文中 JSON 仅为「策略长什么样」的配置样例。

**标注约定**

| 标注 | 含义 |
| --- | --- |
| 【官方】 | 阿里云 / Apache OpenDAL 官方文档或官方仓库 |
| 【社区】 | crates.io / docs.rs / GitHub 的元数据与源码（第一手，但非厂商承诺） |
| 【判断】 | 笔者基于上述事实的推断，可被质疑 |
| 【未证实】 | 检索不到权威来源，不要当结论用 |

---

## 0. 一页结论

| 问题 | 事实 | 选型建议 | 依据 |
| --- | --- | --- | --- |
| Rust 怎么操作 OSS | 只有 OpenDAL 是 Apache 官方项目；没有阿里云官方 Rust 数据面 SDK | 服务端用 `opendal`（`services-oss`）做对象操作 | 【官方】+【判断】 |
| opendal 支持哪些操作 | 声明支持 stat/read/write/list/delete/copy/presign/restore/create_dir，含分片与签名 URL | PutObject→`write`、HeadObject→`stat`、Delete→`delete`、Copy→`copy`、分片→`write_multi_*`、签名 URL→`presign_*` | 【官方】 |
| 谁能签 PostObject policy | 官方多语言 SDK 都能；Rust 侧只有社区 crate `aliyun-oss-rust-sdk` 提供且仅 V1 | 自己实现，直接上 V4；不要把 V1 当长期方案 | 【官方】+【社区】 |
| 问题里的 hmac-sha1 公式 | 那是 V1；官方当前推荐 V4（HMAC-SHA256，签名结果是十六进制） | 用 V4，policy 里要带 `x-oss-credential` / `x-oss-date` 等条件 | 【官方】 |
| STS 最小权限 | 角色策略 ∩ 会话 `Policy`；分片三个动作分别对应 `oss:PutObject` / `oss:AbortMultipartUpload` / `oss:ListParts` | 资源收窄到 `acs:oss:*:*:<bucket>/<prefix>/*` | 【官方】 |
| 浏览器怎么持有临时凭证 | 官方方案就是把 STS 三件套下发给 Web 直传 | 只放内存，绝不落 localStorage；短 TTL；走 CORS 白名单 | 【官方】+【判断】 |
| ListParts 能独立复核吗 | 能查存在性/大小，但官方明确**不推荐**拿它生成「已完成 Part 列表」 | 用 ListParts 校验尺寸与完整性，再用它返回的 ETag 去 Complete | 【官方】+【判断】 |
| 回调比 HeadObject 可靠吗 | 回调 5 秒超时、失败不影响上传、**不自动重试** | 回调是低延迟旁路通知，不是可靠性升级；两者都要对账 | 【官方】+【判断】 |
| `x-oss-user-` 是什么 | 只有 `x-oss-user-agent`，是浏览器 SDK 携带 UA 的头部，与上传确认无关 | 忽略它，别当确认机制 | 【官方】 |

---

## 1. Rust 生态里操作 OSS 的库

### 1.1 版本快照（2026-12-07 取自 crates.io API）

| crate | 最新版 | 发布时间 | 总下载 | 仓库 | 性质 |
| --- | --- | --- | --- | --- | --- |
| `opendal` | 0.59.5 | 2026-10-18 | — | apache/opendal | 【官方】Apache 项目 |
| `opendal-service-oss` | 0.59.5 | 2026-10-18 | — | apache/opendal | 【官方】OSS 服务已拆为独立 crate |
| `reqsign-aliyun-oss` | 4.0.0 | 2026-11-30 | 2,727,924 | apache/reqsign | 【官方】Apache 项目，仅做签名/凭证 |
| `aliyun-oss-client` | 0.13.3 | 2026-06-01 | 92,681 | tu6ge/oss-rs | 【社区】74 个版本，迭代活跃 |
| `aliyun-oss-rust-sdk` | 0.2.2 | 2025-08-27 | 41,384 | dounine/aliyun-oss-rust-sdk | 【社区】自称官方，实为个人仓库 |
| `aliyun-oss-rs` | 0.3.0 | 2026-01-21 | 13,083 | AldenClark/aliyun-oss-rs | 【社区】自述 non-official |

来源：crates.io 搜索 API `https://crates.io/api/v1/crates?q=aliyun`（【社区】元数据）、[opendal crate 页](https://crates.io/crates/opendal)、[reqsign-aliyun-oss](https://crates.io/crates/reqsign-aliyun-oss)、[aliyun-oss-client](https://crates.io/crates/aliyun-oss-client)、[aliyun-oss-rust-sdk](https://crates.io/crates/aliyun-oss-rust-sdk)、[aliyun-oss-rs](https://crates.io/crates/aliyun-oss-rs)。

> 附带事实：`object_store`（arrow-rs）仓库中检索不到 `object_store/src/aliyun` 目录（对 `https://github.com/apache/arrow-rs/tree/main/object_store/src/aliyun` 返回 404），因此**不能**假设它可作为 OSS 后端；这条只说明「未找到」，不代表它永远不会有。【社区】

### 1.2 OpenDAL 的 OSS 能力（【官方】）

官方服务页 <https://opendal.apache.org/services/oss/> 声明的能力字段与你要问的 REST 接口对应关系如下。注意 OpenDAL 是**统一抽象层**，字段名是 Operator 语义，不是 OSS 的接口名：

| 你要问的 | OpenDAL 能力字段 | 声明值 / 说明 |
| --- | --- | --- |
| `PutObject` | `write` | Declared（支持写） |
| `HeadObject` | `stat` | Declared；另有条件 stat（If-Match / If-None-Match / If-Modified-Since / If-Unmodified-Since）与 `stat_with_version` |
| `DeleteObject` | `delete` | Declared；批量删除上限 `delete_max_size = 1,000` |
| `CopyObject` | `copy` | Declared；`copy_can_multi` 支持分段拷贝，`copy_multi_min_size = 100 KiB`、`copy_multi_max_size = 5 GiB` |
| 分片上传 | `write_multi_min_size` / `write_multi_max_size` / `write_can_multi` | `100 KiB` / `5 GiB`；即声明了分片能力 |
| 签名 URL | `presign` / `presign_read` / `presign_stat` / `presign_write` | 均 Declared |

其他声明：`list`（含 `list_with_start_after`、`list_with_versions`、`list_with_deleted`）、`create_dir`、`restore`、`shared`、`file_and_dir_coexist`；OSS 版本控制默认开启（`enable_versioning` 自 0.57.0 起废弃）；`write_with_checksum` 为**条件性**声明，仅标准 OSS 地域 HTTPS 端点上的签名、非 append 写入路径成立。

**OpenDAL 自己能调 STS**：OSS 服务配置项里有 `security_token`、`role_arn`、`role_session_name`、`sts_endpoint`、`external_id`、`oidc_provider_arn`、`oidc_token_file`，并注明「若设置 `role_arn`，会用已知凭证去 AssumeRole」。【官方】<https://opendal.apache.org/services/oss/>

**边界（【判断】）**：OpenDAL 不暴露 `PostObject` / `InitiateMultipartUpload` / `CompleteMultipartUpload` 这类逐接口封装，也没有「签 PostObject policy」的 API；它给的是 `presign_*`（URL 签名）。所以「浏览器表单直传」不是 OpenDAL 的覆盖范围。

### 1.3 `aliyun-oss-rust-sdk` 的真实维护状态（【社区】，逐条可核）

- crates.io 描述写着「阿里云 © Alibaba Cloud Official Oss SDK (标准库)」，但同页 `repository` 字段指向 **`https://github.com/dounine/aliyun-oss-rust-sdk`**，owner 是个人账号 `dounine`（发布者 id 247229）。<https://crates.io/crates/aliyun-oss-rust-sdk>
- 官方组织下的同名仓库不存在：`https://github.com/aliyun/aliyun-oss-rust-sdk` 返回 **404**。
- GitHub 元数据（`https://api.github.com/repos/dounine/aliyun-oss-rust-sdk`）：23 stars、9 forks、2 个 open issue、`pushed_at = 2025-08-27`、`license = Apache-2.0`。
- **许可证自相矛盾**：crates.io 页面标 `MIT`，GitHub API 标 `Apache-2.0`。引用前必须自己确认。
- 规模：0.2.2 源码约 953 行 Rust（crates.io `linecounts`），22 个版本。
- 时间线：最后一次发布 0.2.2 为 2025-08-27，距调研日约 15 个月无新版本。

**结论（【判断】）**：它**不是**阿里云官方维护的 SDK，也不具备「官方」背书；作为关键路径依赖风险偏高，可作为「V1 签名怎么写」的参考实现。

### 1.4 是否存在阿里云官方 Rust SDK？

- OSS API 文档每个接口末尾都有「SDK」小节，逐语言列出对应实现。`PostObject`、`ListParts`、`CompleteMultipartUpload` 三页列出的语言均为 Java / Go / Python / PHP / Node.js / Browser.js / Android / iOS / C++ / .NET / Ruby / C / Harmony 等，**没有 Rust**。【官方】
  - <https://help.aliyun.com/zh/oss/developer-reference/postobject>
  - <https://help.aliyun.com/zh/oss/developer-reference/listparts>
  - <https://help.aliyun.com/zh/oss/developer-reference/completemultipartupload>
- OpenAPI（管控面）侧有社区封装如 `aliyun-openapi-core-rust-sdk`（【社区】<https://crates.io/crates/aliyun-openapi-core-rust-sdk>），但它不是 OSS 数据面，也不能替代直传签名。

**结论（【判断】）**：截至 2026-12-07，Rust 侧没有阿里云官方 OSS 数据面 SDK；官方示例一律是非 Rust 语言。

---

## 2. 谁能签 PostObject policy

### 2.1 逐个 crate 核对结果

| 库 | 能否签 PostObject policy | 证据 |
| --- | --- | --- |
| `aliyun-oss-rust-sdk` 0.2.2 | **能，仅 V1（HMAC-SHA1）** | 源码 `get_upload_object_policy`：【社区】<https://docs.rs/aliyun-oss-rust-sdk/0.2.2/src/aliyun_oss_rust_sdk/async_impl/object.rs.html> |
| `reqsign-aliyun-oss` 4.0.0 | 未见 POST policy API | 文档只描述 `RequestSigner` 的请求头/URL 签名与凭证链（V1/V2/V4）：【官方】<https://docs.rs/reqsign-aliyun-oss/latest/reqsign_aliyun_oss/> |
| `opendal` 0.59.5 | 未见 POST policy API | 能力表只有 `presign_*`：【官方】<https://opendal.apache.org/services/oss/> |
| `aliyun-oss-client` 0.13.3 | 未见 policy 模块 | docs.rs 模块仅 `bucket` / `client` / `object` / `types` / `error`：【社区】<https://docs.rs/aliyun-oss-client/latest/aliyun_oss_client/> |
| `aliyun-oss-rs` 0.3.0 | 【未证实】未逐一核实 | — |
| 官方 Java/Go/Python/PHP/Node SDK | 能，V1 与 V4 都有官方示例 | 【官方】<https://help.aliyun.com/zh/oss/developer-reference/signature-version-4-recommend> |

`aliyun-oss-rust-sdk` 的实现细节（源码可读）：它把 policy 硬编码成包含 `bucket`、`content-length-range`、`["eq","$success_action_status","200"]`、`starts-with $key`、`in $content-type` 五条条件的 JSON，`success_action_status` 固定 200，输出 `access_id` / `host` / `policy` / `signature` / `success_action_status`。签名做法是 `base64(hmac_sha1(secret, base64(policy)))`，与 V1 公式一致；**没有 V4 实现**。【社区】

### 2.2 V1 签名的正确性要点（【官方】）

来源：<https://help.aliyun.com/zh/oss/developer-reference/signature-version-1>、<https://help.aliyun.com/zh/oss/developer-reference/postobject>

**policy 结构**

- `policy` 必须同时含 `expiration` 与 `conditions`；`expiration` 用 ISO8601 GMT，如 `2023-12-03T13:00:00.000Z`。
- `conditions` 用于约束表单域取值。官方表格列出的字段与匹配方式：

| 字段 | 可用匹配方式 |
| --- | --- |
| `bucket` | `bucket`（精确） |
| `content-length-range` | `["content-length-range", min, max]`（字节） |
| `success_action_status` | `eq` / `eq-ci` / `starts-with` / `starts-with-ci` / `in` / `in-ci` / `not-in` / `not-in-ci` |
| `key` | 同上 |
| `content-type` | 同上 |
| `cache-control` | 同上 |

- 同一字段写了多条条件时，**以最后一条为准**（官方明确说明，别写语义冲突的条件）。
- `$` 是变量前缀，要表达字面 `$` 需转义 `\$`。

**签名公式**

- `StringToSign = base64(policy)`
- `Signature = base64(hmac-sha1(AccessKeySecret, StringToSign))`
- 表单三个字段 `OSSAccessKeyId` / `policy` / `Signature` **要么都给、要么都不给**；给任何一个缺另外两个会返回 `InvalidArgument`。
- 表单与 policy 必须 UTF-8；`policy` 字段本身是 base64 后的值。

**`success_action_status`**

- 有效值 `200` / `201` / `204`（默认 `204`）。
- `200` 或 `204` → 返回空文档 + 对应状态码；`201` → 返回 **XML**（含 `PostResponse` 的 `Bucket` / `ETag` / `Location`）。
- 未设置或非法值 → 空文档 + `204`。
- 若 policy 里用 `["eq","$success_action_status","201"]` 钉死，则表单必须提交 `201`，否则条件不匹配。

**`Content-Disposition` 表单字段**

- 它是 PostObject 的合法表单域，用途是「指定该 Object 被下载时的名称」（语义见 RFC 2616）。
- 但它**不在**官方 policy 条件字段表里。能否用 `{"Content-Disposition": "..."}` 这种任意字段精确匹配来钉死 —— 【未证实】：官方 PostObject 示例的 policy 中确实出现过 `{"A": "a"}` 这类任意字段条件，说明机制上可能允许；但正文没有承诺 `Content-Disposition` 可作为条件。若要强约束它，需自行实测或改用回调/后端改写。

**其他硬约束**

- `file` **必须是最后一个表单域**；其余表单域无顺序要求。
- 表单域 key ≤ 8 KB，value ≤ 2 MB（错误码 `FieldItemTooLong`）。
- `PostObject` 单对象上限 **5 GB**（`EntityTooLarge`）。
- **PostObject 不支持分片上传，也不支持断点续传**——官方 FAQ 原文：「此方案是使用HTML表单上传的方式上传文件，不支持基于分片上传大文件和基于分片断点续传的场景。」【官方】<https://help.aliyun.com/zh/oss/user-guide/obtain-signature-information-from-the-server-and-upload-data-to-oss>
- `PostObject` 需要 `oss:PutObject` 权限。

### 2.3 关键纠偏：V4 才是官方推荐（【官方】）

V1 页面顶部原话：「OSS支持更安全的V4签名算法，建议您使用V4签名。」所以**只实现 hmac-sha1 等于主动选了一个「不推荐」的版本**。V4 要点（来源 <https://help.aliyun.com/zh/oss/developer-reference/signature-version-4-recommend>）：

- `StringToSign = base64(policy)`，与 V1 相同。
- `Signature = hex(hmac-sha256(SigningKey, StringToSign))`，**结果是十六进制**，不是 base64。
- `SigningKey` 是一条 HMAC 链（首层 key 是字符串 `"aliyun_v4"` 拼接 AccessKeySecret）：
  `kDate = hmac_sha256("aliyun_v4" + secret, date)` → `kRegion = hmac(kDate, region)` → `kService = hmac(kRegion, "oss")` → `SigningKey = hmac(kService, "aliyun_v4_request")`。
- V4 独有且**必填**的表单域：`x-oss-signature-version`（固定 `OSS4-HMAC-SHA256`）、`x-oss-credential`（格式 `<AccessKeyId>/<date>/<region>/oss/aliyun_v4_request`，`date` 为 `YYYYMMDD`）、`x-oss-date`（如 `20231203T121212Z`）、`x-oss-signature`（注意字段名不是 `Signature`）。
- 用 STS 时**额外**必填 `x-oss-security-token`。
- V4 的 policy `conditions` 必须把上述字段一起写进去（官方样例含 `{"x-oss-signature-version": ...}`、`{"x-oss-credential": ...}`、`{"x-oss-date": ...}`、`{"x-oss-security-token": ...}`）。
- `x-oss-date` 的三条时间规则：允许服务端比它晚最多 **15 分钟**；从它起算有效期**不超过 7 天**；它必须与派生 SigningKey 用的 `date` **同一天**，且与 policy 内的 `x-oss-date` 一致。
- 官方给的 V4 policy 样例里还包含 `content-length-range`、`["eq","$success_action_status","201"]`、`starts-with $key`、`in $content-type`、`not-in $cache-control`。

【判断】如果要自己实现，正确的落点是 V4；只在必须兼容老代码时才写 V1，且两者不要混用（表单字段名、摘要算法、编码方式全不同）。

### 2.4 自己实现时的检查清单（【判断】，由 2.2/2.3 事实推导）

1. 用 UTC 生成 `expiration`，格式对齐 `YYYY-MM-DDTHH:mm:ss.sssZ`。
2. 对**最终 JSON 原文**做 base64 后签名；签完不要再美化/重排 JSON。
3. 表单提交的每个值必须与 policy 条件逐字一致，尤其是 `success_action_status`、`key`、`content-type`。
4. 前端永远拿不到 AccessKeySecret；只拿 policy + signature + 临时凭证。
5. `file` 放最后；不要让浏览器覆盖你设定好的 `Content-Type`（可用 `x-oss-content-type` 表单域，其优先级高于 file 域的 Content-Type）。

---

## 3. STS AssumeRole 的最小权限

### 3.1 API 事实（【官方】<https://help.aliyun.com/zh/ram/developer-reference/api-sts-2015-04-01-assumerole>）

- **调用者限制**：不能用阿里云主账号调用，只能是 RAM 用户或 RAM 角色，且调用者需具备 `AliyunSTSAssumeRoleAccess`（或等效自定义策略）。
- **请求参数**：
  - `RoleArn`（必填）：`acs:ram::<account_id>:role/<role_name>`。
  - `RoleSessionName`（必填）：2~64 字符，用于操作审计区分实际操作者。
  - `DurationSeconds`（可选）：**最小 900 秒**，默认 3600，上限为角色的 `MaxSessionDuration`。
  - `Policy`（可选）：**1~2048 字符**的会话策略，用于进一步收窄权限。
  - `ExternalId`（可选，防混淆代理人）、`SourceIdentity`（可选，跨会话追踪）。
- **返回**：`Credentials` 含 `AccessKeyId` / `AccessKeySecret` / `SecurityToken` / `Expiration`。
- **权限叠加规则（最重要）**：会话 `Policy` 与角色策略取**交集**；不传 `Policy` 则完全等于角色策略。OSS 的 RAM Policy 文档同样确认：「如果通过 STS 临时凭证访问 OSS，RAM 用户最终获得的权限是 RAM 角色权限与 STS 会话策略的交集。」【官方】<https://help.aliyun.com/zh/oss/user-guide/ram-policy>

### 3.2 最小权限策略长什么样

先看 Action 与 API 的对应（【官方】<https://help.aliyun.com/zh/oss/user-guide/multipart-upload> 的「API和权限说明」表）：

| 要允许的接口 | 需要的 Action |
| --- | --- |
| `InitiateMultipartUpload` | `oss:PutObject` |
| `UploadPart` | `oss:PutObject` |
| `CompleteMultipartUpload` | `oss:PutObject` |
| `AbortMultipartUpload` | `oss:AbortMultipartUpload` |
| `ListParts` | `oss:ListParts` |

所以「只允许对某个 `prefix/*` 做 PutObject、AbortMultipartUpload、ListParts」的角色策略就是三条 Action 打在一个对象级资源上：

```json
{
  "Version": "1",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": [
        "oss:PutObject",
        "oss:AbortMultipartUpload",
        "oss:ListParts"
      ],
      "Resource": "acs:oss:*:*:<bucket-name>/<prefix>/*"
    }
  ]
}
```

配套的 Resource 规则（【官方】<https://help.aliyun.com/zh/oss/user-guide/ram-policy>）：

- 对象级资源写 `acs:oss:*:*:<bucket>/<prefix>/*`；**Bucket 级操作**（如 `oss:ListObjects`）必须把 Resource 写成 Bucket 本身 `acs:oss:*:*:<bucket>`，不能靠对象级通配符覆盖。
- 官方明确警告：**不要写 `acs:oss:*:*:/*`**，这不是有效的 Resource 格式，过不了授权校验。
- Deny 优先于 Allow；判断顺序是「显式 Deny → 显式 Allow → 默认拒绝」。
- 官方「仅写权限（`oss:PutObject`）」场景佐证最小权限可行：只给写权限时，`ls`/下载会返回 403，这是预期行为。

【判断】若要更紧，还可以在会话 `Policy` 里叠加 `oss:prefix` 条件（官方 ListObjects 示例用过 `oss:Prefix` 条件键），把 STS 凭证限定到单次上传的 key 前缀；但 `oss:Prefix` 主要用于列举类操作，是否对 `PutObject` 生效需实测——【未证实】。

### 3.3 浏览器里怎么安全持有临时凭证

**事实层面（【官方】）**：官方「服务端签名直传」方案本身就是——后端 AssumeRole 拿 STS，然后用临时凭证 + 预设 policy 算签名，把 `policy` / `signature` / `x-oss-credential` / `x-oss-date` / `x-oss-security-token` 一起发给 Web，Web 用表单 POST 到 Bucket 域名完成直传；官方说明这样「整个过程中不会泄露业务服务器的长期密钥」。<https://help.aliyun.com/zh/oss/user-guide/obtain-signature-information-from-the-server-and-upload-data-to-oss>
该页面同时给出 CORS 必要配置：来源（生产应收窄到业务域名）、允许 Methods `POST / PUT / GET`、允许 Headers `*`。

**工程做法（【判断】，无官方条文）**：

- 凭证只放在**内存**：模块级变量 / React state / 闭包。刷新即丢、重新换取，是最省心的取舍。
- **绝不写** `localStorage`、`sessionStorage`、IndexedDB、Cookie，也不进 URL query（URL 会进访问日志、Referer、浏览器历史）。官方也提醒 URL 携带回调参数存在暴露风险。
- TTL 按「一次上传会话」设：`DurationSeconds` 取 900~3600，够传完即可；不要为了省一次 AssumeRole 而拉长。
- 后端下发前做授权：谁能上传到哪个 `prefix` 由后端决定，`key` 用 `starts-with` 钉死，不要信任前端传来的任意 key。
- `RoleSessionName` 带上用户/工单标识，事后可按会话审计。

---

## 4. 分片上传：后端如何独立复核，而不是信任客户端

### 4.1 `CompleteMultipartUpload` 的校验语义（【官方】<https://help.aliyun.com/zh/oss/developer-reference/completemultipartupload>）

- 调用方**必须提供所有有效 Part 的列表（PartNumber + ETag）**；OSS 收到后**逐一验证**每个 Part 的有效性，全部通过才合并成 Object。
- OSS 在 Complete 时会确认「除最后一个 Part 以外所有 Part 的大小是否都 ≥ 100 KB」，并检查每个 PartNumber 与 ETag。
- `PartNumber` 取值 1~10000，**可以不连续但必须升序**。
- 同一 Object 可同时存在多个 UploadId；Complete 掉一个后该 UploadId 失效，其余不受影响。
- 因此：**伪造/错配的 ETag 会被 OSS 直接拒绝**——这是第一道（服务端强制的）防线，不依赖客户端诚实。

配额（【官方】<https://help.aliyun.com/zh/oss/user-guide/multipart-upload>）：单对象 ≤ 48.8 TB；分片数 1~10000；单片 100 KB~5 GB（最后一片可小于 100 KB）；单次 `ListParts` 最多返回 1000 片。

### 4.2 `ListParts` 能给什么，以及官方的反向警告（【官方】<https://help.aliyun.com/zh/oss/developer-reference/listparts>）

- 入参：`uploadId`（必填）、`max-parts`（默认/最大 1000）、`part-number-marker`（翻页）、`encoding-type`。
- 出参：`Part` 列表，每项含 `PartNumber` / `LastModified` / `ETag` / `Size`；顶层含 `IsTruncated`、`NextPartNumberMarker`。
- 排序：按 PartNumber 升序。
- 权限：`oss:ListParts`。
- **官方明确不推荐**用 ListParts 的返回去「生成已上传成功的 Part 列表」，原文：「建议使用本地记录的数据生成Part列表，不推荐使用ListParts返回结果中的Part Number和ETag值生成已经上传成功的Part列表。原因是通过UploadID上传的Part可能存在被误覆盖的风险……最终无法验证OSS上的Part数据与原始上传内容的一致性和完整性。」

【判断】这条把「用 ListParts 独立复核」的预期拉回现实：ListParts 是**观察**工具，不是**真相源**。它能证明「此刻 OSS 上这些 part 存在且大小是这些」，但不能证明「这些 part 就是当初那一份」。

### 4.3 一个不信任客户端的复核流程（【判断】，由 4.1/4.2 推导）

1. **后端建票据时就定死计划**：`bucket` / `key` / `uploadId` / 总字节数 / 分片大小 / 分片数 / `content-type` / 过期时间，全部入库。`uploadId` 由后端调 `InitiateMultipartUpload` 生成（或至少由后端记录），不让浏览器凭空给一个。
2. **浏览器只回传 `uploadId`（和可选的 part 列表）**；回传的 ETag 一律当「提示」，不当证据。
3. **后端调 `ListParts` 翻页取全量**，做四项校验：
   - part 序号集合恰好是 `1..N`（不多不少）；
   - 每一片 `Size` 等于按总大小与分片大小推算的期望值（最后一片 ≤ 期望值）；
   - `Σ Size == 票据登记的总字节数`；
   - 每片 `ETag` 非空。
4. **后端用自己从 `ListParts` 拿到的 ETag 组装 `CompleteMultipartUpload`**，而不是用客户端回传的 ETag —— 这样客户端无法指定「把哪些 part 拼进去」。这一步同时获得 OSS 的逐片校验（4.1）。
5. **Complete 成功后再 `HeadObject`**：核对 `Content-Length`、`ETag`、`x-oss-hash-crc64ecma`（若前端曾上报 crc64）。
6. **收尾残余风险**：ListParts 与 Complete 之间的时间窗内 part 被覆盖 → 用一次性 key 前缀 + `x-oss-forbid-overwrite: true` + 短 TTL 把窗口压小；失败就 `AbortMultipartUpload` 清碎片（未 Abort 的碎片会**持续计费**，见 4.5）。
7. **别用 `x-oss-complete-all: yes` 做校验**：它让 OSS 自行列举并合并，官方明确「执行过程中无法检测正在上传或者漏传的 Part，因此用户需要自己确保Part的完整性」。

### 4.4 ETag 不是 MD5（【官方】）

- `PostObject` 响应元素说明：ETag「不是其内容的MD5值」。
- `CompleteMultipartUpload` 响应元素说明：分片合并出的 Object，ETag「基于一定计算规则生成的唯一值，但不是其内容的MD5值」，并**不建议**用 ETag 当 MD5 校验完整性。
- 想要内容级校验，用 `Content-MD5`（请求头）或 `x-oss-hash-crc64ecma`（响应头 / 回调变量 `crc64`）。

【判断】所以「后端拿 ETag 与本地计算的 MD5 比对」这条路对 PostObject 和分片上传都不成立。

### 4.5 碎片与 Abort（【官方】）

- 分片上传中断且未调用 `AbortMultipartUpload` 时，已上传分片会作为**碎片**留在 Bucket 并**持续产生存储费用**。
- 清理方式：控制台「碎片管理」、生命周期规则、`AbortMultipartUpload`。
- 所以票据过期/失败时必须有一条 Abort 的补偿路径。

---

## 5. UploadCallback 与「客户端确认 + HeadObject」

### 5.1 回调机制的事实（【官方】<https://help.aliyun.com/zh/oss/developer-reference/callback>）

- **支持接口**：`PutObject`、`PostObject`、`CompleteMultipartUpload`（V2 SDK 的上传管理器、预签名 URL 也支持）。
- **地域**：仅部分地域支持（华东1/2、华北1/2/3/5/6、华南1/2/3、西南1、中国香港、美国、日本、新加坡、马来西亚、印尼、菲律宾、德国、英国、阿联酋）；英国（伦敦）恒定发 SNI。
- **投递语义（关键）**：
  - 回调必须在 **5 秒内**响应，超时视为失败；
  - **回调失败不影响文件上传成功**；
  - **回调失败不会自动重试**。
- **参数形态**：`callback` 是 JSON 再 base64；`callbackBody` 可用系统变量 `${bucket}`、`${object}`、`${etag}`、`${size}`、`${mimeType}`、`${crc64}`、`${contentMd5}`（仅 PutObject/PostObject 非空）、`${operation}`、`${reqId}`、`${clientIp}` 等；自定义变量走 `callback-var`（key 必须以 `x:` 开头且小写），在 `callbackBody` 里用 `${x:xxx}` 引用。
- **传参位置**：`PutObject` / `CompleteMultipartUpload` 用请求头 `x-oss-callback` / `x-oss-callback-var`（推荐），且**必须计入 Canonical Headers 参与签名**；`PostObject` 只能用表单域 `callback` + 每个自定义变量一个独立表单域；预签名 URL 也可把 `callback` 拼进 URL。
- **来源验证**：`authorization = base64(rsa_sign(private_key, url_decode(path) + query_string + "\n" + body, md5))`；公钥从 `x-oss-pub-key-url` 取（须以 `http(s)://gosspublic.alicdn.com/` 开头），官方建议缓存公钥。签名验证是**可选**的。
- **响应覆盖**：`CompleteMultipartUpload` 若带回调，原本的响应体（如 JSON）会被回调返回的内容覆盖。
- 冲突规则：请求头 `x-oss-callback-var` 与 URL 参数 `callback-var` 二者只能存在一个（否则报 `0007-00000106`）。【官方】<https://help.aliyun.com/zh/oss/user-guide/0007-00000106>

### 5.2 `x-oss-user-` 到底是什么

- 检索到的官方 `x-oss-user-` 前缀头部只有 **`x-oss-user-agent`**：因为浏览器不允许改 `User-Agent`，OSS 的浏览器侧 SDK 默认额外发 `x-oss-user-agent` 作为 SDK UA；OSS 日志管理升级公告说明会把该头拼接到访问日志的 `user_agent` 字段。 【官方】<https://help.aliyun.com/noticelist/articleid/1060842266.html>
- 社区侧可见的实例：`ali-oss` 6.0.2 在 CORS 预检时报 `Request header field x-oss-user-agent is not allowed`，说明它确实是前端 SDK 主动发的头。 【社区】<https://github.com/ali-sdk/ali-oss/issues/575>
- 它是**请求元信息**，不携带任何「上传已完成/已成功」的确认语义。【判断】
- 除 `x-oss-user-agent` 外，**未发现**其他 `x-oss-user-` 机制。【未证实】

【判断】所以「`x-oss-user-` 机制是否比客户端确认 + HeadObject 更可靠」这个问法本身不成立：它不是确认机制。

### 5.3 对比与建议

| 维度 | UploadCallback | 客户端确认 + 后端 HeadObject |
| --- | --- | --- |
| 触发方 | OSS | 客户端，后端核实 |
| 投递保证 | 单次、5 秒超时、**不重试** → 本质「至多一次」 | 客户端可重试/轮询 → 可实现「至少一次」 |
| 失败是否影响上传 | **不影响**，上传仍成功 | — |
| 需要公网可达 URL | 是（且需证书/SNI 正确） | 否 |
| 地域限制 | 有（见 5.1） | 无 |
| 可信度 | RSA 签名可验，但验证可选 | 走 OSS 鉴权 API，读的是 OSS 自身状态 |
| 能拿到什么 | `etag`/`size`/`crc64`/`mimeType`/`object` 等，随回调请求体 | HeadObject 的 `Content-Length`/`ETag`/`x-oss-hash-crc64ecma` |
| 延迟 | 低（上传完即回调） | 取决于客户端何时来确认 |

**建议（【判断】）**：

- 不要把回调当成「更可靠」的替代品。官方文档自己写明了它不重试、失败不回流，这决定了它只适合做**通知/加速**，不能做账。
- 可靠的做法是：**OSS 状态为唯一真相源**。不管走哪条路，后端都要能独立执行 `ListParts`（分片）或 `HeadObject`（单文件）来定案；回调只是让定案更早发生。
- 若两者都做：回调里只做「标记待核对」，真正落账仍走 `ListParts`/`HeadObject`，避免回调伪造（若未验签）或重复投递带来的脏数据。

---

## 6. 选型建议

### 6.1 推荐组合（【判断】）

| 场景 | 上传通道 | 校验 | 备注 |
| --- | --- | --- | --- |
| 小文件（≤5 GB）、不需要断点 | STS + `PostObject`（**V4**） | 后端 `HeadObject`（`Content-Length` / `crc64`） | 浏览器直传，后端只发签名 |
| 大文件 / 需要断点续传 | STS + 分片（`Initiate` / `UploadPart` / `Complete`） | 后端 `ListParts` 复核尺寸后用其 ETag 去 Complete，再 `HeadObject` | `PostObject` 做不到这件事 |
| 服务端自己的对象操作 | `opendal`（`services-oss`） | — | stat/delete/copy/presign 都够 |

### 6.2 Rust 侧的具体取舍

- **对象操作**：用 `opendal`。理由是 Apache 官方、能力表明确、配置项原生支持 STS/`role_arn`；`aliyun-oss-rust-sdk` 停在 0.2.2 且非官方，不适合当关键路径。
- **PostObject policy 签名**：自己实现 V4（约 40 行 HMAC 链），或复用 `aliyun-oss-rust-sdk` 的 V1 思路但必须补 V4；不要为了「有个库」而把 V1 固化下来。
- **只做 URL 签名**（若最终选预签名 URL 而不是表单）：`reqsign-aliyun-oss` 是 Apache 项目、支持 V1/V2/V4 与 AssumeRole 凭证链，适合当纯签名层。
- **STS**：`opendal` 的 `role_arn` 或 `reqsign` 的 `AssumeRoleCredentialProvider` 都能代劳；也可直接用阿里云 STS 的 OpenAPI（Rust 侧无官方 SDK，需自己拼请求或找社区封装——【未证实】有成熟官方替代）。

### 6.3 明确不建议

- ❌ 把 `aliyun-oss-rust-sdk` 当「阿里云官方 SDK」依赖（描述与仓库地址不符，许可证信息还自相矛盾）。
- ❌ 用 `ListParts` 的返回当作「Part 列表真相源」（官方明确反对）。
- ❌ 用 ETag 当 MD5 做内容校验（PostObject 与分片上传的 ETag 都不是 MD5）。
- ❌ 把 STS 凭证写进 `localStorage` 或 URL。
- ❌ 只实现 V1 hmac-sha1 就上线（官方已建议 V4）。
- ❌ 把回调当作上传成功的最终凭证。

---

## 7. 官方文档索引

| 主题 | 链接 |
| --- | --- |
| OpenDAL OSS 服务能力与配置 | <https://opendal.apache.org/services/oss/> |
| PostObject（表单域、响应、错误码） | <https://help.aliyun.com/zh/oss/developer-reference/postobject> |
| POST V1 签名（policy + 公式） | <https://help.aliyun.com/zh/oss/developer-reference/signature-version-1> |
| POST V4 签名（推荐） | <https://help.aliyun.com/zh/oss/developer-reference/signature-version-4-recommend> |
| 服务端签名直传（含 CORS、STS、V4 示例、不支持分片） | <https://help.aliyun.com/zh/oss/user-guide/obtain-signature-information-from-the-server-and-upload-data-to-oss> |
| CompleteMultipartUpload | <https://help.aliyun.com/zh/oss/developer-reference/completemultipartupload> |
| ListParts | <https://help.aliyun.com/zh/oss/developer-reference/listparts> |
| 分片上传（配额、权限映射、碎片计费） | <https://help.aliyun.com/zh/oss/user-guide/multipart-upload> |
| 上传回调 Callback | <https://help.aliyun.com/zh/oss/developer-reference/callback> |
| callback-var 与 URL 参数冲突 | <https://help.aliyun.com/zh/oss/user-guide/0007-00000106> |
| OSS RAM Policy（资源格式、Deny 优先、STS 交集） | <https://help.aliyun.com/zh/oss/user-guide/ram-policy> |
| STS AssumeRole API | <https://help.aliyun.com/zh/ram/developer-reference/api-sts-2015-04-01-assumerole> |
| `x-oss-user-agent` 与访问日志 | <https://help.aliyun.com/noticelist/articleid/1060842266.html> |

---

## 8. 未证实 / 待实测清单

1. `{"Content-Disposition": "..."}` 能否作为 PostObject policy 条件（官方表格未列该字段，但示例出现过任意字段条件）。
2. `aliyun-oss-rs` 0.3.0 是否提供 PostObject policy / V4 签名（未读其源码）。
3. `aliyun-oss-client` 是否在 `client` 模块内藏有 policy 能力（docs.rs 模块列表未见，但未逐页读源码）。
4. `oss:Prefix` 条件是否对 `oss:PutObject` 生效（官方仅示例用于 `oss:ListObjects`）。
5. 阿里云是否存在官方 Rust OpenAPI SDK（未找到官方页面；社区有 `aliyun-openapi-core-rust-sdk`）。
6. `x-oss-user-` 前缀下除 `x-oss-user-agent` 外的其他机制。
7. V1 签名在新建 Bucket 上是否会被强制关闭（官方只说「建议 V4」，未读到 V1 下线时间表）。

---

## 附：检索方法

- 阿里云文档：`help.aliyun.com` 的 `.md` 原始格式（页面右上「复制 MD 格式」对应的路由），比渲染页更完整。
- crates.io：`/api/v1/crates/<name>` 与 `?q=` 搜索 API，取版本、发布时间、下载量、仓库地址。
- docs.rs：crate 文档 + `/src/` 源码页，用于核实签名公式与 policy 字段。
- GitHub API：`/repos/<owner>/<repo>`，取 `pushed_at`、`stars`、`license`。
- 所有链接均于 2026-12-07 访问。
