# 文档结构规范

本规范适用于 `docs/` 下全部文档。

## 树状组织

文档按目录树组织，[README.md](../README.md) 是根文档。

- 每个目录的 `README.md` 是该目录文档树的根，目录中的其它文档与子目录中的文档均为其子文档。
- 子目录没有 `README.md` 时，其中的文档归属最近祖先目录的 `README.md`。
- 目录的 `README.md` 必须登记本目录及子目录中的其它文档。
- 目录的 `README.md` 有权规定本目录及子目录中其它文档的编写规范，这些文档必须遵守。

## 板块

`docs/` 下的一级目录为一个板块，一个板块对应一类读者目标。板块索引见 [README.md](../README.md)。

`docs/` 根目录只存放文档索引 [README.md](../README.md)，内容文档必须归入板块。

## 新增文件

- 新增文件必须先判定所属板块，再按该板块 `README.md` 的规定放置。
- 跨板块共用的规范放入 `conventions/` 板块。
- 仓库根目录的文档只保留 `README.md`、`AGENTS.md` 与 `GLOSSARY.md`，其余文档放入 `docs/`。
- 没有合适板块时，新建板块并同步更新 [README.md](../README.md)。
