//! Permissions of the signed-in user, computed like the server does.
//!
//! The result only decides what the interface shows. The server has the last word on each call.

use std::fmt;
use std::ops::BitOr;
use std::time::SystemTime;

use crate::ids::Id;
use crate::model::{Channel, Member, OverrideField, RelationshipStatus, Server};
use crate::state::StoatState;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Permissions(u64);

macro_rules! permissions {
    ($($name:ident = $bit:literal),+ $(,)?) => {
        impl Permissions {
            $(pub const $name: Self = Self(1 << $bit);)+
        }
        const NAMES: &[(&str, Permissions)] = &[$((stringify!($name), Permissions::$name),)+];
    };
}

permissions! {
    MANAGE_CHANNEL = 0,
    MANAGE_SERVER = 1,
    MANAGE_PERMISSIONS = 2,
    MANAGE_ROLE = 3,
    MANAGE_CUSTOMISATION = 4,
    KICK_MEMBERS = 6,
    BAN_MEMBERS = 7,
    TIMEOUT_MEMBERS = 8,
    ASSIGN_ROLES = 9,
    CHANGE_NICKNAME = 10,
    MANAGE_NICKNAMES = 11,
    CHANGE_AVATAR = 12,
    REMOVE_AVATARS = 13,
    VIEW_CHANNEL = 20,
    READ_MESSAGE_HISTORY = 21,
    SEND_MESSAGE = 22,
    MANAGE_MESSAGES = 23,
    MANAGE_WEBHOOKS = 24,
    INVITE_OTHERS = 25,
    SEND_EMBEDS = 26,
    UPLOAD_FILES = 27,
    MASQUERADE = 28,
    REACT = 29,
    CONNECT = 30,
    SPEAK = 31,
    VIDEO = 32,
    MUTE_MEMBERS = 33,
    DEAFEN_MEMBERS = 34,
    MOVE_MEMBERS = 35,
    LISTEN = 36,
    MENTION_EVERYONE = 37,
    MENTION_ROLES = 38,
    BYPASS_SLOWMODE = 39,
    VIEW_AUDIT_LOGS = 40,
    USE_EXTERNAL_EMOJIS = 41,
}

impl Permissions {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(0x000F_FFFF_FFFF_FFFF);
    const VIEW_ONLY: Self = Self::VIEW_CHANNEL.with(Self::READ_MESSAGE_HISTORY);
    const DIRECT_MESSAGE: Self = Self::VIEW_ONLY
        .with(Self::SEND_MESSAGE)
        .with(Self::INVITE_OTHERS)
        .with(Self::SEND_EMBEDS)
        .with(Self::UPLOAD_FILES)
        .with(Self::CONNECT)
        .with(Self::SPEAK)
        .with(Self::LISTEN)
        .with(Self::VIDEO)
        .with(Self::MANAGE_CHANNEL)
        .with(Self::REACT)
        .with(Self::MASQUERADE);

    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }

    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// `true` when every bit of `other` is present.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    fn apply(self, change: OverrideField) -> Self {
        Self((self.0 | change.a.cast_unsigned()) & !change.d.cast_unsigned())
    }

    /// Name and value of each permission, in the order of the bits.
    pub fn names() -> impl Iterator<Item = (&'static str, Self)> {
        NAMES.iter().copied()
    }
}

impl BitOr for Permissions {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        self.with(other)
    }
}

impl fmt::Debug for Permissions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(
                Self::names()
                    .filter(|(_, p)| self.contains(*p))
                    .map(|(name, _)| name),
            )
            .finish()
    }
}

/// Last steps that a server and a channel share: voice restrictions and timeout.
fn restrict(mut permissions: Permissions, member: &Member, now: SystemTime) -> Permissions {
    if !member.can_publish {
        permissions = permissions.without(Permissions::SPEAK | Permissions::VIDEO);
    }
    if !member.can_receive {
        permissions = permissions.without(Permissions::LISTEN);
    }
    if member.timeout.is_some_and(|end| end.get() > now) {
        permissions = Permissions(permissions.0 & Permissions::VIEW_ONLY.0);
    }
    permissions
}

/// Overrides of the roles of a member, lowest role first.
fn role_overrides<'a>(
    server: &'a Server,
    member: &'a Member,
    find: impl Fn(&Id) -> Option<OverrideField> + 'a,
) -> impl Iterator<Item = OverrideField> + 'a {
    let mut roles: Vec<(i64, OverrideField)> = member
        .roles
        .iter()
        .filter_map(|id| Some((server.roles.get(id)?.rank, find(id)?)))
        .collect();
    roles.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
    roles.into_iter().map(|(_, change)| change)
}

impl StoatState {
    fn is_privileged(&self) -> bool {
        self.user(self.me()).is_some_and(|user| user.privileged)
    }

    /// Permissions of the user on a whole server.
    pub fn server_permissions(&self, server: &Id, now: SystemTime) -> Permissions {
        let Some(server) = self.server(server) else {
            return Permissions::NONE;
        };
        if self.is_privileged() || server.owner == *self.me() {
            return Permissions::ALL;
        }
        let Some(member) = self.member(&server.id, self.me()) else {
            return Permissions::NONE;
        };
        let start = Permissions(server.default_permissions.cast_unsigned());
        let all = role_overrides(server, member, |id| Some(server.roles.get(id)?.permissions))
            .fold(start, Permissions::apply);
        restrict(all, member, now)
    }

    /// Permissions of the user in a channel.
    pub fn channel_permissions(&self, channel: &Id, now: SystemTime) -> Permissions {
        let Some(channel) = self.channel(channel) else {
            return Permissions::NONE;
        };
        if self.is_privileged() {
            return Permissions::ALL;
        }
        match channel {
            Channel::SavedMessages { user, .. } if user == self.me() => Permissions::ALL,
            Channel::SavedMessages { .. } => Permissions::NONE,
            Channel::DirectMessage(dm) => {
                if !dm.recipients.contains(self.me()) {
                    return Permissions::NONE;
                }
                let other = dm.recipients.iter().find(|user| *user != self.me());
                let can_write = other.and_then(|user| self.user(user)).is_some_and(|user| {
                    user.relationship == RelationshipStatus::Friend || user.bot.is_some()
                });
                if can_write {
                    Permissions::DIRECT_MESSAGE
                } else {
                    Permissions::VIEW_ONLY
                }
            }
            Channel::Group(group) if group.owner == *self.me() => Permissions::ALL,
            Channel::Group(group) if group.recipients.contains(self.me()) => {
                Permissions::VIEW_ONLY
                    | group
                        .permissions
                        .map_or(Permissions::DIRECT_MESSAGE, |bits| {
                            Permissions(bits.cast_unsigned())
                        })
            }
            Channel::Group(_) => Permissions::NONE,
            Channel::TextChannel(text) => {
                let Some(server) = self.server(&text.server) else {
                    return Permissions::NONE;
                };
                if server.owner == *self.me() {
                    return Permissions::ALL;
                }
                let Some(member) = self.member(&server.id, self.me()) else {
                    return Permissions::NONE;
                };
                let start = Permissions(server.default_permissions.cast_unsigned())
                    .apply(text.default_permissions.unwrap_or_default());
                let on_server =
                    role_overrides(server, member, |id| Some(server.roles.get(id)?.permissions));
                let on_channel =
                    role_overrides(server, member, |id| text.role_permissions.get(id).copied());
                let all = restrict(
                    on_server.chain(on_channel).fold(start, Permissions::apply),
                    member,
                    now,
                );
                if all.contains(Permissions::VIEW_CHANNEL) {
                    all
                } else {
                    Permissions::NONE
                }
            }
        }
    }

    /// Rank of a member. The smallest rank is the highest. The owner is above every role.
    pub fn member_rank(&self, server: &Id, user: &Id) -> Option<i64> {
        let server = self.server(server)?;
        if server.owner == *user {
            return Some(i64::MIN);
        }
        let member = self.member(&server.id, user)?;
        Some(
            member
                .roles
                .iter()
                .filter_map(|id| Some(server.roles.get(id)?.rank))
                .min()
                .unwrap_or(i64::MAX),
        )
    }

    /// `true` when the user is above another member, which moderation requires.
    pub fn outranks(&self, server: &Id, user: &Id) -> bool {
        match (
            self.member_rank(server, self.me()),
            self.member_rank(server, user),
        ) {
            (Some(mine), Some(theirs)) => mine < theirs,
            _ => false,
        }
    }
}
