# 日志规范

本规范适用于 `backend/` 下全部 Rust 代码发出的日志。

## 调用入口

服务进程的日志由 `tracing` 发出，由 `tracing_subscriber` 初始化（见 `backend/src/main.rs`）。

| 用途 | 宏 |
|---|---|
| 事件 | `trace!`、`debug!`、`info!`、`warn!`、`error!` |

- 禁止新增 `println!`、`print!`、`eprintln!`、`eprint!`、`dbg!`，以下两处例外：
  - CLI 子命令面向用户的输出（`backend/src/cli.rs`）。
  - 日志初始化之前的启动失败消息（`backend/src/main.rs` 的配置加载失败分支）。
- 禁止使用 span 与 `#[instrument]`。

## 级别

| 级别 | 记录内容 | 判据 | 发布环境 |
|---|---|---|---|
| `error` | 不变量被破坏、流程无法继续、请求失败 | 出现即代表代码缺陷或外部故障 | 输出 |
| `warn` | 可恢复的异常与降级 | 流程继续，结果与预期不同 | 输出 |
| `info` | 流程里程碑 | 每次启动或每项任务一条量级 | 过滤 |
| `debug` | 状态转移与分支细节 | 每次操作一条量级，排障时需要 | 过滤 |
| `trace` | 逐条请求、逐次迭代的细节 | 定向排查时临时开启 | 过滤 |

- 选级按记录点的读者与出现频率判定，不按主观严重程度。
- 部署环境过滤 `info` 及以下级别，现场只保留 `warn` 与 `error`；具体取值由配置项 `[server].log_level` 决定。

## 事件文本

- 消息使用英文 ASCII。
- 消息以全小写起始，结尾不加标点，单词数不超过 8 个。
- 消息陈述已完成的动作，例如 `loaded config`、`server listening`、`request handling failed`、`failed to bind address`。

## 字段

- 动态值通过字段传入，消息字面量禁止出现 `{}`、`{:?}` 等格式占位符。
- 字段名使用 snake_case。
- 错误值用 `?err` 输出 `Debug`，用 `%err` 输出 `Display`。

```rust
info!(config = %config_path.display(), "loaded config");
error!(%error, "database operation failed");
```

## target

- target 使用模块路径默认值，例如 `home_storage_backend::api`。
- 禁止在日志宏中传入 `target` 参数。

## 记录位置

- 请求处理路径禁止逐条写 `info` 及以上级别；逐请求日志只允许 `debug` 与 `trace`。
- 循环体内的日志只允许 `debug` 与 `trace`。
- 每次操作一条量级的路径使用 `debug`，例如单次数据库读写与上传状态转移。
- `warn` 与 `error` 的重复出现是缺陷，用修复消除。

## 必需记录点

| 节点 | 内容 | 级别 |
|---|---|---|
| 启动与配置加载 | 已加载的配置文件路径 | `info` |
| 服务监听 | 实际监听地址 | `info` |
| 外部依赖失败 | 打开数据库失败、构造 OSS/STS 客户端失败、HTTP 服务异常退出 | `error` |
| 降级 | 未配置 `sts.role_arn` 导致分片上传不可用 | `warn` |
| 维护任务结果 | 过期清理与物理删除数量、对账的孤儿与缺失数量 | `info`（对账发现缺失或孤儿时 `warn`） |
| 请求处理失败 | 内部错误上下文与数据库错误 | `error` |

## 输出与过滤

- 服务进程的日志级别由配置项 `[server].log_level` 与命令行全局参数 `--log-level` 控制，取值为 `tracing_subscriber::EnvFilter` 表达式。
- 定向排查时通过 `--log-level` 或修改配置文件临时提级；禁止把调试用的提级配置提交进仓库。
- 日志输出到 stderr；保存日志时重定向到 `tmp/` 下的文件，`tmp/` 已由 `.gitignore` 忽略。
- 临时添加的诊断日志在提交前删除；需要长期保留的诊断日志按事件文本与字段规则书写。
