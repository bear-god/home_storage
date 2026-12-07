# 领域文档

说明工程类技能在探索代码库时应如何消费本仓库的领域文档。

## 探索之前先读

- 仓库根目录的 **`GLOSSARY.md`**，或
- 若存在仓库根目录的 **`GLOSSARY-MAP.md`**：它指向每个上下文各自的 `GLOSSARY.md`，读取与当前主题相关的那些。
- **`docs/adr/`**：读与即将改动的区域相关的 ADR。多上下文仓库中，还要看 `src/<context>/docs/adr/` 下属于该上下文的决策。

如果这些文件不存在，**静默继续**。不要指出它们缺失，也不要主动建议先创建。`/domain-modeling` 技能（经由 `/grill-with-docs` 和 `/improve-codebase-architecture` 到达）会在术语或决策真正确定时按需创建。

## 文件结构

本仓库是单上下文（single-context）：

```
/
├── GLOSSARY.md
├── docs/adr/
│   ├── 0001-....md
│   └── 0002-....md
└── src/
```

多上下文（根目录存在 `GLOSSARY-MAP.md` 时）：

```
/
├── GLOSSARY-MAP.md
├── docs/adr/                          ← 系统级决策
└── src/
    ├── ordering/
    │   ├── GLOSSARY.md
    │   └── docs/adr/                  ← 上下文级决策
    └── billing/
        ├── GLOSSARY.md
        └── docs/adr/
```

## 使用术语表词汇

当输出中出现领域概念（issue 标题、重构提案、假设、测试名称），使用 `GLOSSARY.md` 中定义的术语，不要漂移到术语表明确避免的同义词。

如果需要概念尚未收录：这是一个信号 —— 要么你在发明项目不用的语言（重新考虑），要么存在真实缺口（记下来交给 `/domain-modeling`）。

## 标记 ADR 冲突

如果输出与已有 ADR 矛盾，明确指出来，而不是悄悄覆盖：

> _与 ADR-0007（event-sourced orders）矛盾，但值得重开，因为……_
