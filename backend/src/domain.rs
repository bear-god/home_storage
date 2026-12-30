//! 上传意图 / 文件的状态机。
//!
//! 这张表里最重要的不是状态名，而是**谁能触发哪条跃迁**（issue #8）：
//!
//! - 客户端只能把自己的 intent 从 `Pending` 推到 `Completed`，以及对它 `Abort`；
//! - `Active` **只能**由服务端在 `HeadObject` 复核之后写入；
//! - `Expired` 只能由服务端的定时任务写入。
//!
//! 把「谁」编进类型而不是留给调用方自觉，是这条信任边界唯一的落地点。

use std::fmt;

/// 成员角色。权限从高到低为超级管理员、管理员、家人。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// 超级管理员，用户名固定为 `root`，不可通过成员管理接口创建、停用或降级。
    Root,
    /// 管理员，可管理家人账号并清理回收站。
    Admin,
    /// 家人，普通家庭成员。
    User,
}

impl Role {
    /// 与数据库 `members.role` 取值一一对应的稳定字符串（全小写）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Root => "root",
            Role::Admin => "admin",
            Role::User => "user",
        }
    }

    /// 从数据库或接口里的字符串还原，未知值返回 `None`。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "root" => Some(Role::Root),
            "admin" => Some(Role::Admin),
            "user" => Some(Role::User),
            _ => None,
        }
    }

    /// 解析成员管理接口可分配的角色：只接受 `admin` 与 `user`，拒绝 `root` 与未知值。
    pub fn parse_assignable(raw: &str) -> Option<Self> {
        match Self::parse(raw) {
            Some(Role::Root) | None => None,
            Some(role) => Some(role),
        }
    }

    /// 是否拥有管理能力（成员管理与回收站清理）。
    pub const fn can_manage(self) -> bool {
        matches!(self, Role::Admin | Role::Root)
    }

    /// 操作者能否管理目标角色：超级管理员可管理管理员与家人，管理员只能管理家人。
    pub const fn can_manage_target(self, target: Role) -> bool {
        matches!(
            (self, target),
            (Role::Root, Role::Admin | Role::User) | (Role::Admin, Role::User)
        )
    }

    /// 是否为超级管理员。
    pub const fn is_root(self) -> bool {
        matches!(self, Role::Root)
    }
}

/// 一条记录的阶段。`Active` 是唯一对成员可见的阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// 已签发票据，对象还没确认到达。
    Pending,
    /// 客户端声称传完了；服务端尚未复核。
    Completed,
    /// 服务端 `HeadObject` 复核通过。唯一可见态。
    Active,
    /// 超时未完成。行保留作审计。
    Expired,
    /// 主动放弃：客户端取消，或服务端判定对象不会到达。
    Aborted,
}

impl Status {
    /// 与数据库 `files.status` 取值一一对应的稳定字符串（全小写）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Completed => "completed",
            Status::Active => "active",
            Status::Expired => "expired",
            Status::Aborted => "aborted",
        }
    }

    /// 从数据库里的字符串还原。未知值返回 `None`，由调用方决定怎么报错。
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Status::Pending),
            "completed" => Some(Status::Completed),
            "active" => Some(Status::Active),
            "expired" => Some(Status::Expired),
            "aborted" => Some(Status::Aborted),
            _ => None,
        }
    }

    /// 终态：不再接受任何事件。
    pub const fn is_terminal(self) -> bool {
        matches!(self, Status::Active | Status::Expired | Status::Aborted)
    }
}

/// 触发跃迁的事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// 客户端调 `POST /api/uploads/{id}/complete`。
    ObjectConfirmed,
    /// 服务端 `HeadObject` + magic bytes 复核通过。
    Verified,
    /// 超过 24 h 仍未 `Active`。
    Expire,
    /// 客户端取消，或服务端判定对象不会到达。
    Abort,
}

impl Event {
    /// `Display` 输出里使用的稳定字符串（全小写）。
    pub const fn as_str(self) -> &'static str {
        match self {
            Event::ObjectConfirmed => "object_confirmed",
            Event::Verified => "verified",
            Event::Expire => "expire",
            Event::Abort => "abort",
        }
    }
}

/// 谁在触发。信任边界的载体。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// 浏览器 / 已登录成员。
    Client,
    /// 本服务自己（复核、定时任务）。
    Server,
}

/// 拒绝一次跃迁的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionError {
    /// 这个事件在源状态下没有定义。
    NotAllowed {
        /// 跃迁发生前的状态。
        from: Status,
        /// 被拒绝的事件。
        event: Event,
    },
    /// 事件本身合法，但不该由这个角色触发。
    ActorNotPermitted {
        /// 被拒绝的事件。
        event: Event,
        /// 触发者。
        actor: Actor,
    },
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransitionError::NotAllowed { from, event } => {
                write!(
                    f,
                    "status {} does not accept event {}",
                    from.as_str(),
                    event.as_str()
                )
            }
            TransitionError::ActorNotPermitted { event, actor } => {
                write!(f, "event {} is not allowed for {:?}", event.as_str(), actor)
            }
        }
    }
}

impl std::error::Error for TransitionError {}

fn permitted_actors(event: Event) -> &'static [Actor] {
    match event {
        Event::ObjectConfirmed => &[Actor::Client],
        Event::Abort => &[Actor::Client, Actor::Server],
        Event::Verified | Event::Expire => &[Actor::Server],
    }
}

/// 计算跃迁。不碰 IO，纯函数，便于穷举测试。
///
/// # Errors
///
/// 角色无权触发该事件时返回 [`TransitionError::ActorNotPermitted`]；
/// 事件在该状态下没有定义时返回 [`TransitionError::NotAllowed`]。
pub fn transition(from: Status, event: Event, actor: Actor) -> Result<Status, TransitionError> {
    if !permitted_actors(event).contains(&actor) {
        return Err(TransitionError::ActorNotPermitted { event, actor });
    }

    let next = match (from, event) {
        (Status::Pending, Event::ObjectConfirmed) => Status::Completed,
        (Status::Completed, Event::Verified) => Status::Active,
        (Status::Pending | Status::Completed, Event::Expire) => Status::Expired,
        (Status::Pending | Status::Completed, Event::Abort) => Status::Aborted,
        _ => return Err(TransitionError::NotAllowed { from, event }),
    };

    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_STATUSES: [Status; 5] = [
        Status::Pending,
        Status::Completed,
        Status::Active,
        Status::Expired,
        Status::Aborted,
    ];
    const ALL_EVENTS: [Event; 4] = [
        Event::ObjectConfirmed,
        Event::Verified,
        Event::Expire,
        Event::Abort,
    ];
    const ALL_ACTORS: [Actor; 2] = [Actor::Client, Actor::Server];

    #[test]
    fn status_strings_round_trip() {
        for status in ALL_STATUSES {
            assert_eq!(Status::parse(status.as_str()), Some(status));
        }
        assert_eq!(Status::parse("nope"), None);
    }

    #[test]
    fn role_strings_round_trip_and_assignable_excludes_root() {
        for role in [Role::Root, Role::Admin, Role::User] {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
        assert_eq!(Role::parse("superuser"), None);
        assert_eq!(Role::parse_assignable("root"), None);
        assert_eq!(Role::parse_assignable("admin"), Some(Role::Admin));
        assert_eq!(Role::parse_assignable("user"), Some(Role::User));
        assert_eq!(Role::parse_assignable("bogus"), None);
        assert!(Role::Root.can_manage());
        assert!(Role::Admin.can_manage());
        assert!(!Role::User.can_manage());
        assert!(Role::Root.can_manage_target(Role::Admin));
        assert!(Role::Root.can_manage_target(Role::User));
        assert!(!Role::Root.can_manage_target(Role::Root));
        assert!(Role::Admin.can_manage_target(Role::User));
        assert!(!Role::Admin.can_manage_target(Role::Admin));
        assert!(!Role::Admin.can_manage_target(Role::Root));
        for target in [Role::Root, Role::Admin, Role::User] {
            assert!(!Role::User.can_manage_target(target));
        }
        assert!(Role::Root.is_root());
        assert!(!Role::Admin.is_root());
    }

    #[test]
    fn client_moves_pending_to_completed() {
        assert_eq!(
            transition(Status::Pending, Event::ObjectConfirmed, Actor::Client),
            Ok(Status::Completed)
        );
    }

    #[test]
    fn only_server_can_activate() {
        // 这就是 #8 的核心：客户端无论怎么调都进不了 active。
        assert_eq!(
            transition(Status::Completed, Event::Verified, Actor::Client),
            Err(TransitionError::ActorNotPermitted {
                event: Event::Verified,
                actor: Actor::Client,
            })
        );
        assert_eq!(
            transition(Status::Completed, Event::Verified, Actor::Server),
            Ok(Status::Active)
        );
    }

    #[test]
    fn client_cannot_forge_completion_skipping_upload() {
        // 已经是 completed 时再确认一次，属于未定义跃迁，不能借此直接跳 active。
        assert_eq!(
            transition(Status::Completed, Event::ObjectConfirmed, Actor::Client),
            Err(TransitionError::NotAllowed {
                from: Status::Completed,
                event: Event::ObjectConfirmed,
            })
        );
    }

    #[test]
    fn expiry_and_abort_cover_both_unfinished_states() {
        for from in [Status::Pending, Status::Completed] {
            assert_eq!(
                transition(from, Event::Expire, Actor::Server),
                Ok(Status::Expired)
            );
            assert_eq!(
                transition(from, Event::Abort, Actor::Client),
                Ok(Status::Aborted)
            );
            assert_eq!(
                transition(from, Event::Abort, Actor::Server),
                Ok(Status::Aborted)
            );
        }
    }

    #[test]
    fn terminal_states_accept_nothing() {
        for from in ALL_STATUSES.into_iter().filter(|s| s.is_terminal()) {
            for event in ALL_EVENTS {
                for actor in ALL_ACTORS {
                    assert!(
                        transition(from, event, actor).is_err(),
                        "terminal status {} must not accept {}/{:?}",
                        from.as_str(),
                        event.as_str(),
                        actor
                    );
                }
            }
        }
    }

    /// 穷举 5×4×2 的组合，确保没有任何一条会 panic，且「成功」的跃迁都落在预期集合里。
    #[test]
    fn exhaustive_matrix_has_no_surprises() {
        for from in ALL_STATUSES {
            for event in ALL_EVENTS {
                for actor in ALL_ACTORS {
                    let got = transition(from, event, actor);
                    let expect_ok = matches!(
                        (from, event, actor),
                        (Status::Pending, Event::ObjectConfirmed, Actor::Client)
                            | (Status::Completed, Event::Verified, Actor::Server)
                            | (Status::Pending, Event::Expire, Actor::Server)
                            | (Status::Completed, Event::Expire, Actor::Server)
                            | (Status::Pending, Event::Abort, Actor::Client)
                            | (Status::Pending, Event::Abort, Actor::Server)
                            | (Status::Completed, Event::Abort, Actor::Client)
                            | (Status::Completed, Event::Abort, Actor::Server)
                    );
                    assert_eq!(
                        got.is_ok(),
                        expect_ok,
                        "{}/{}/{:?} result mismatch: {got:?}",
                        from.as_str(),
                        event.as_str(),
                        actor
                    );
                }
            }
        }
    }
}
