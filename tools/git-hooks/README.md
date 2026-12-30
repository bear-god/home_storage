# Git 钩子

安装到当前克隆的 hooks 目录：

```bash
python tools/git-hooks/install.py
```

| 钩子 | 作用 |
|---|---|
| `commit-msg` | commit type 不是 `docs` 时，检查暂存的 `backend/` `.rs` 与 `scripts/` `.py` 文件；注释有新增或修改即拒绝提交（删除允许） |

规则见[注释规范](../../docs/conventions/comment-convention.md#注释变更规则)。
