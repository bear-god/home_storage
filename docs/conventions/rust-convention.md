# Rust 编程规范

本规范适用于 `backend/` 下的全部 Rust 代码。

## 模块组织

### 文件布局

模块文件与模块同名，子模块放入同名目录。

| 模块 | 文件 |
|---|---|
| `foo` | `backend/src/foo.rs` |
| `foo` 的子模块 `bar` | `backend/src/foo/bar.rs` |
| `foo/bar` 的子模块 `baz` | `backend/src/foo/bar/baz.rs` |

禁止 `mod.rs` 文件。

### 子模块声明

子模块在父模块文件内声明，声明放在文件顶部，按模块名字母序排列。

在 `backend/src/foo.rs` 中：

```rust
mod bar;
mod qux;
```

### 命名

文件与目录名使用英文 snake_case，与模块名一致；禁止中文名、拼音与大小写混用。

禁止用 `#[path]` 属性把模块指向布局之外的文件。

### 反例

| 反例 | 改法 |
|---|---|
| `backend/src/foo/mod.rs` | `backend/src/foo.rs` |
| `backend/src/foo/bar/mod.rs` | `backend/src/foo/bar.rs` |
| `backend/src/foo.rs` 与 `backend/src/foo/mod.rs` 并存 | 保留 `backend/src/foo.rs` |
| `#[path = "other.rs"] mod foo;` | `backend/src/foo.rs` |

## 运行期文本

运行期呈现给用户，或写入日志与诊断输出的文本，必须使用英文，且只含 ASCII 字符。

| 对象 | 范围 |
|---|---|
| 命令行文案 | CLI 子命令的输出、`clap` 的 `about` |
| 日志 | 本仓库发出的全部日志，不分级别 |
| 接口错误 | HTTP 错误响应的 `message` 字段；`code` 字段使用英文 snake_case |
| 诊断文本 | `panic!`、`expect()`、`assert!` 的消息，以及测试与示例里的字符串 |
| 配置值 | 配置文件与模板中的默认值 |

- 判定按字符进行：字符串字面量含任何非 ASCII 字符（`×`、`—`、全角标点）即违规。
- 注释不适用本规则；由文档注释生成的 `#[doc = "..."]` 属性按注释处理。
- 配置文件模板中的 `#` 注释按注释处理。
- Web 前端面向家庭的界面文案使用简体中文，由前端按错误 `code` 映射，不在本规范范围内。
