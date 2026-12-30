-- 0001_init.sql
--
-- 依据：#8（members / files / thumbs 与上传状态机）、#10（sessions 与成员管理）。
--
-- 注意：`PRAGMA foreign_keys` 与 `journal_mode` 是**连接级**设置，不写在这里——
-- 它们由 `db::connect_with` 在每条连接上设置。写进迁移只会影响跑迁移的那一条连接。

CREATE TABLE members (
    id            TEXT    PRIMARY KEY,
    username      TEXT    COLLATE NOCASE NOT NULL UNIQUE,
    password_hash TEXT    NOT NULL,
    role          TEXT    NOT NULL DEFAULT 'user' CHECK (role IN ('root', 'admin', 'user')),
    created_at    INTEGER NOT NULL,
    disabled_at   INTEGER
);

-- 一条记录同时承载「上传意图」与「文件」两个阶段（#8）。
-- 对象是否已经落桶，不改变这条记录的身份。
CREATE TABLE files (
    id             TEXT    PRIMARY KEY,
    object_key     TEXT    NOT NULL UNIQUE,
    original_name  TEXT    NOT NULL,
    content_type   TEXT    NOT NULL,
    size_bytes     INTEGER NOT NULL,

    -- 以下四列由客户端上报：不可信，只用于展示与排序。
    width          INTEGER,
    height         INTEGER,
    duration_ms    INTEGER,
    taken_at       INTEGER,

    status         TEXT    NOT NULL
                   CHECK (status IN ('pending', 'completed', 'active', 'expired', 'aborted')),
    uploaded_by    TEXT    NOT NULL REFERENCES members (id),

    created_at     INTEGER NOT NULL,
    completed_at   INTEGER,
    verified_at    INTEGER,
    last_verify_at INTEGER,
    deleted_at     INTEGER
);

-- 时间线的唯一查询路径：只扫可见行，按 COALESCE(taken_at, created_at) 倒序。
-- 是部分索引 + 表达式索引，所以软删除不会让它失效，也不需要重建。
CREATE INDEX files_timeline
    ON files (COALESCE(taken_at, created_at) DESC, id DESC)
    WHERE status = 'active' AND deleted_at IS NULL;

-- 缩略图与视频封面共用一张表：加档位时不动主表。
CREATE TABLE thumbs (
    file_id    TEXT NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    variant    TEXT NOT NULL CHECK (variant IN ('320', '1280', 'cover')),
    object_key TEXT NOT NULL,
    format     TEXT NOT NULL CHECK (format IN ('webp', 'jpeg')),
    status     TEXT NOT NULL CHECK (status IN ('present', 'missing', 'failed')),
    PRIMARY KEY (file_id, variant)
);

-- 服务端会话。只存 token 的 sha256，数据库泄露也无法直接重放（#10）。
CREATE TABLE sessions (
    id           TEXT    PRIMARY KEY,
    member_id    TEXT    NOT NULL REFERENCES members (id) ON DELETE CASCADE,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    expires_at   INTEGER NOT NULL,
    user_agent   TEXT,
    revoked_at   INTEGER
);

CREATE INDEX sessions_member ON sessions (member_id) WHERE revoked_at IS NULL;
