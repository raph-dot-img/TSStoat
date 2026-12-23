//! Turns what the instance says into what the interface shows.
//!
//! These functions have no side effect, except that they give a handle to each file. Names and
//! texts stay as they are: the interface removes deceptive characters and signals them, which
//! it could not do if this module had already removed them. Values that the interface would
//! *use*, such as a colour or an address, are checked here and dropped if they are not plain.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tss_ipc as ipc;
use tss_stoat::model::{
    BannedUser, Category, Channel, Embed, Emoji, EmojiParent, File, FileMetadata, FileTag, Group,
    Invite, InvitePreview, Member, Message, Mutuals, OverrideField, Presence, RelationshipStatus,
    Role, Server, ServerBan, SessionInfo, SystemMessage, TextChannel, Timestamp, User, UserProfile,
};
use tss_stoat::permissions::Permissions;
use tss_stoat::state::StoatState;
use tss_stoat::{ApiErrorKind, Error, FileId, Id, Instance, InviteCode, Text};

use crate::media::{MediaBook, MediaSource};

/// Bytes of a form around an attachment. The limit of the instance covers the whole request.
const FORM_MARGIN: u64 = 4096;

/// An identifier of the interface, made from a checked identifier.
///
/// Both sides accept only ASCII letters, digits, `-` and `_`, and the longest source is shorter
/// than the limit of the interface. A test covers each source.
pub(crate) trait Handle: Sized {
    fn from_checked(text: String) -> Option<Self>;
}

macro_rules! handles {
    ($($name:ident),* $(,)?) => {$(
        impl Handle for ipc::$name {
            fn from_checked(text: String) -> Option<Self> {
                Self::new(text)
            }
        }
    )*};
}

handles!(
    UserId,
    ServerId,
    ChannelId,
    RoleId,
    EmojiId,
    InviteCode,
    AccountSessionId,
    MediaRef,
    PreviewRef,
    MessageId,
    UploadId,
    KeyRef,
    MembersRef,
    DeviceId,
    AuditEntryId,
);

#[expect(clippy::expect_used, reason = "the source has a stricter form")]
pub(crate) fn handle<T: Handle>(text: String) -> T {
    T::from_checked(text).expect("a checked identifier")
}

/// Identifier of the interface for an object of the instance.
pub(crate) fn id<T: Handle>(id: &Id) -> T {
    handle(id.as_str().to_owned())
}

fn ids<'a, T: Handle>(list: impl IntoIterator<Item = &'a Id>) -> Vec<T> {
    list.into_iter().map(id).collect()
}

fn code(code: &InviteCode) -> ipc::InviteCode {
    handle(code.as_str().to_owned())
}

fn text(text: Option<&Text>) -> Option<String> {
    text.filter(|text| !text.is_empty())
        .map(|text| text.as_str().to_owned())
}

fn non_empty(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

pub(crate) fn millis(time: SystemTime) -> ipc::TimestampMs {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO);
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn date(date: Timestamp) -> ipc::TimestampMs {
    i64::try_from(date.get().unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

/// A plain hexadecimal colour. Stoat also permits gradients and variables of its style sheet,
/// which would let a server write in the style of the page.
fn colour(colour: Option<&String>) -> Option<String> {
    colour
        .filter(|colour| {
            colour.strip_prefix('#').is_some_and(|digits| {
                matches!(digits.len(), 3 | 4 | 6 | 8)
                    && digits.bytes().all(|b| b.is_ascii_hexdigit())
            })
        })
        .cloned()
}

fn web_address(address: Option<&Text>) -> Option<String> {
    text(address).filter(|address| {
        ["https://", "http://"].iter().any(|scheme| {
            address
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })
    })
}

fn permissions(bits: OverrideField) -> ipc::PermissionOverride {
    ipc::PermissionOverride {
        allow: bits.a.cast_unsigned(),
        deny: bits.d.cast_unsigned(),
    }
}

fn presence(user: &User) -> ipc::Presence {
    if !user.online {
        return ipc::Presence::Offline;
    }
    match user
        .status
        .as_ref()
        .and_then(|status| status.presence.as_ref())
    {
        Some(Presence::Idle) => ipc::Presence::Idle,
        Some(Presence::Focus) => ipc::Presence::Focus,
        Some(Presence::Busy) => ipc::Presence::Busy,
        Some(Presence::Invisible) => ipc::Presence::Invisible,
        Some(Presence::Online | Presence::Unknown(_)) | None => ipc::Presence::Online,
    }
}

fn relationship(status: &RelationshipStatus) -> ipc::Relationship {
    match status {
        RelationshipStatus::User => ipc::Relationship::Me,
        RelationshipStatus::Friend => ipc::Relationship::Friend,
        RelationshipStatus::Outgoing => ipc::Relationship::Outgoing,
        RelationshipStatus::Incoming => ipc::Relationship::Incoming,
        RelationshipStatus::Blocked => ipc::Relationship::Blocked,
        RelationshipStatus::BlockedOther => ipc::Relationship::BlockedByOther,
        RelationshipStatus::None | RelationshipStatus::Unknown(_) => ipc::Relationship::None,
    }
}

fn abilities(held: Permissions) -> ipc::Abilities {
    let can = |permission| held.contains(permission);
    let send = can(Permissions::SEND_MESSAGE);
    ipc::Abilities {
        send,
        attach: send && can(Permissions::UPLOAD_FILES),
        react: can(Permissions::REACT),
        manage_messages: can(Permissions::MANAGE_MESSAGES),
        manage_channel: can(Permissions::MANAGE_CHANNEL),
        manage_server: can(Permissions::MANAGE_SERVER),
        manage_roles: can(Permissions::MANAGE_ROLE),
        manage_permissions: can(Permissions::MANAGE_PERMISSIONS),
        kick: can(Permissions::KICK_MEMBERS),
        ban: can(Permissions::BAN_MEMBERS),
        timeout: can(Permissions::TIMEOUT_MEMBERS),
        assign_roles: can(Permissions::ASSIGN_ROLES),
        manage_nicknames: can(Permissions::MANAGE_NICKNAMES),
        change_own_nickname: can(Permissions::CHANGE_NICKNAME),
        invite: can(Permissions::INVITE_OTHERS),
        manage_emojis: can(Permissions::MANAGE_CUSTOMISATION),
        view_audit_log: can(Permissions::VIEW_AUDIT_LOGS),
    }
}

/// `true` for a channel that belongs in the list of conversations.
///
/// The instance also sends the direct messages that the user closed.
#[must_use]
pub fn is_listed(channel: &Channel) -> bool {
    !matches!(channel, Channel::DirectMessage(dm) if !dm.active)
}

/// Limits of the account, as the instance announces them.
#[must_use]
pub fn limits(instance: &Instance, me: &Id, now: SystemTime) -> ipc::Limits {
    let small = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    let account = instance.limits.for_account(me, now);
    ipc::Limits {
        message_length: small(account.message_length),
        attachments: small(account.message_attachments),
        attachment_bytes: account
            .file_sizes
            .get(FileTag::Attachments.as_str())
            .copied()
            .unwrap_or(u64::MAX)
            .min(instance.limits.body_size.saturating_sub(FORM_MARGIN)),
        group_members: small(instance.limits.group_size),
    }
}

/// Error for the interface. It never carries a text of the instance (I7).
#[must_use]
pub fn error(error: &Error) -> ipc::ApiError {
    use ipc::ErrorCode;
    let wait = |code, time: Duration| {
        ipc::ApiError::retry_after(code, u64::try_from(time.as_millis()).unwrap_or(u64::MAX))
    };
    match error {
        Error::RateLimited { retry_after } => wait(ErrorCode::RateLimited, *retry_after),
        Error::Api { kind, .. } => match kind {
            ApiErrorKind::InSlowmode { retry_after } => wait(ErrorCode::RateLimited, *retry_after),
            ApiErrorKind::LockedOut | ApiErrorKind::DiscriminatorChangeRatelimited => {
                ErrorCode::RateLimited.into()
            }
            ApiErrorKind::CompromisedPassword | ApiErrorKind::ShortPassword => {
                ErrorCode::WeakPassword.into()
            }
            ApiErrorKind::UsernameTaken => ErrorCode::UsernameTaken.into(),
            ApiErrorKind::InvalidUsername => ErrorCode::InvalidUsername.into(),
            ApiErrorKind::Blacklisted | ApiErrorKind::EmailFailed => ErrorCode::EmailRefused.into(),
            ApiErrorKind::InvalidCredentials => ErrorCode::InvalidCredentials.into(),
            ApiErrorKind::InvalidToken | ApiErrorKind::DisallowedMfaMethod => {
                ErrorCode::InvalidMfaCode.into()
            }
            _ if error.is_invalid_session() => ErrorCode::NotLoggedIn.into(),
            ApiErrorKind::NotFound => ErrorCode::NotFound.into(),
            ApiErrorKind::MissingPermission(_)
            | ApiErrorKind::NotFriends
            | ApiErrorKind::Blocked
            | ApiErrorKind::BlockedByOther
            | ApiErrorKind::Banned => ErrorCode::PermissionDenied.into(),
            ApiErrorKind::AlreadyFriends | ApiErrorKind::AlreadySentRequest => {
                ErrorCode::Conflict.into()
            }
            ApiErrorKind::PayloadTooLarge
            | ApiErrorKind::TooManyAttachments
            | ApiErrorKind::TooManyReplies
            | ApiErrorKind::GroupTooLarge
            | ApiErrorKind::FileTooLarge => ErrorCode::TooLarge.into(),
            ApiErrorKind::FileTypeNotAllowed => ErrorCode::UnsupportedFile.into(),
            _ => ErrorCode::InstanceRejected.into(),
        },
        Error::Connect | Error::ConnectionLost | Error::Timeout => ErrorCode::Offline.into(),
        Error::Proxy => ErrorCode::ProxyFailed.into(),
        Error::InvalidRequest(_) => ErrorCode::BadRequest.into(),
        Error::FileTooLarge { .. } => ErrorCode::TooLarge.into(),
        Error::Unsupported(_) => ErrorCode::Unsupported.into(),
        Error::InvalidUrl(_) => ErrorCode::InvalidInstance.into(),
        Error::InvalidResponse(_) | Error::ResponseTooLarge { .. } => {
            ErrorCode::InstanceRejected.into()
        }
        Error::Tls => ErrorCode::Internal.into(),
    }
}

/// Security of a conversation. The answer comes from the encryption layer, never from Stoat.
pub type SecurityOf<'a> = &'a (dyn Fn(&Id) -> ipc::ConversationSecurity + Send + Sync);

/// Makes the views of one state of the account.
#[derive(Clone, Copy)]
pub struct Views<'a> {
    pub state: &'a StoatState,
    pub media: &'a MediaBook,
    pub security: SecurityOf<'a>,
    pub now: SystemTime,
}

impl Views<'_> {
    fn image(&self, file: Option<&File>) -> Option<ipc::MediaRef> {
        let file = file?;
        Some(self.media.handle(MediaSource::Image {
            tag: file.tag.clone(),
            id: file.id.clone(),
        }))
    }

    #[must_use]
    pub fn user(&self, user: &User) -> ipc::UserView {
        let status = user.status.as_ref();
        ipc::UserView {
            id: id(&user.id),
            username: user.username.clone(),
            discriminator: user.discriminator.clone(),
            display_name: non_empty(user.display_name.as_ref()),
            avatar: self.image(user.avatar.as_ref()),
            presence: presence(user),
            status_text: text(status.and_then(|status| status.text.as_ref())),
            // The instance could give this label to somebody else.
            relationship: match relationship(&user.relationship) {
                _ if user.id == *self.state.me() => ipc::Relationship::Me,
                ipc::Relationship::Me => ipc::Relationship::None,
                other => other,
            },
            bot: user.bot.is_some(),
        }
    }

    pub(crate) fn users<'b>(
        &self,
        users: impl IntoIterator<Item = &'b User>,
    ) -> Vec<ipc::UserView> {
        users.into_iter().map(|user| self.user(user)).collect()
    }

    /// Profile page. The caller fills `trust`, which Stoat cannot know.
    #[must_use]
    pub fn profile(
        &self,
        user: &User,
        profile: &UserProfile,
        mutuals: &Mutuals,
    ) -> ipc::ProfileView {
        ipc::ProfileView {
            user: self.user(user),
            bio: text(profile.content.as_ref()),
            background: self.image(profile.background.as_ref()),
            mutual_friends: ids(&mutuals.users),
            mutual_servers: ids(&mutuals.servers),
            trust: None,
        }
    }

    #[must_use]
    pub fn role(&self, role: &Role) -> ipc::RoleView {
        ipc::RoleView {
            id: id(&role.id),
            name: role.name.clone(),
            colour: colour(role.colour.as_ref()),
            hoist: role.hoist,
            rank: role.rank,
            permissions: permissions(role.permissions),
        }
    }

    #[must_use]
    pub fn server(&self, server: &Server) -> ipc::ServerView {
        let mut roles: Vec<&Role> = server.roles.values().collect();
        roles.sort_by_key(|role| (role.rank, &role.id));
        // A category with a strange identifier cannot be shown. Its channels stay visible.
        let shown = |category: &Category| {
            Some(ipc::CategoryView {
                id: ipc::CategoryId::new(category.id.as_str())?,
                title: category.title.clone(),
                channels: ids(&category.channels),
            })
        };
        let categories: Vec<ipc::CategoryView> =
            server.categories.iter().filter_map(shown).collect();
        let channels = ids(&server.channels)
            .into_iter()
            .filter(|channel| {
                !categories
                    .iter()
                    .any(|category| category.channels.contains(channel))
            })
            .collect();
        ipc::ServerView {
            id: id(&server.id),
            name: server.name.clone(),
            description: text(server.description.as_ref()),
            icon: self.image(server.icon.as_ref()),
            owner: id(&server.owner),
            channels,
            categories,
            roles: roles.into_iter().map(|role| self.role(role)).collect(),
            default_permissions: server.default_permissions.cast_unsigned(),
            abilities: abilities(self.state.server_permissions(&server.id, self.now)),
        }
    }

    #[must_use]
    pub fn channel(&self, channel: &Channel) -> ipc::ChannelView {
        let this = channel.id();
        let mut view = ipc::ChannelView {
            id: id(this),
            kind: ipc::ChannelKind::SavedNotes,
            name: String::new(),
            description: None,
            icon: None,
            server: channel.server().map(id),
            owner: None,
            recipients: ids(channel.recipients()),
            last_message_at: channel.last_message_id().map(|id| millis(id.created_at())),
            unread: self.state.is_unread(this),
            mentions: self.state.unread(this).map_or(0, |unread| {
                u32::try_from(unread.mentions.len()).unwrap_or(u32::MAX)
            }),
            nsfw: false,
            default_permissions: None,
            role_permissions: Vec::new(),
            abilities: abilities(self.state.channel_permissions(this, self.now)),
            security: (self.security)(this),
        };
        match channel {
            Channel::SavedMessages { .. } => view.abilities = personal(view.abilities),
            Channel::DirectMessage(_) => {
                view.kind = ipc::ChannelKind::Direct;
                view.abilities = personal(view.abilities);
            }
            Channel::Group(group) => self.fill_group(&mut view, group),
            Channel::TextChannel(channel) => self.fill_text(&mut view, channel),
        }
        view
    }

    fn fill_group(&self, view: &mut ipc::ChannelView, group: &Group) {
        view.kind = ipc::ChannelKind::Group;
        view.name.clone_from(&group.name);
        view.description = text(group.description.as_ref());
        view.icon = self.image(group.icon.as_ref());
        view.owner = Some(id(&group.owner));
        view.nsfw = group.nsfw;
        // Only the owner of a group removes a member, whatever the permissions say.
        let owner = group.owner == *self.state.me();
        view.abilities = ipc::Abilities {
            manage_channel: view.abilities.manage_channel,
            manage_messages: view.abilities.manage_messages,
            invite: view.abilities.invite,
            manage_permissions: view.abilities.manage_permissions,
            kick: owner,
            ..personal(view.abilities)
        };
    }

    fn fill_text(&self, view: &mut ipc::ChannelView, channel: &TextChannel) {
        view.kind = if channel.voice.is_some() {
            ipc::ChannelKind::ServerVoice
        } else {
            ipc::ChannelKind::ServerText
        };
        view.name.clone_from(&channel.name);
        view.description = text(channel.description.as_ref());
        view.icon = self.image(channel.icon.as_ref());
        view.nsfw = channel.nsfw;
        view.default_permissions =
            Some(permissions(channel.default_permissions.unwrap_or_default()));
        let mut roles: Vec<_> = channel.role_permissions.iter().collect();
        roles.sort_by_key(|(role, _)| *role);
        view.role_permissions = roles
            .into_iter()
            .map(|(role, bits)| ipc::RolePermissions {
                role: id(role),
                permissions: permissions(*bits),
            })
            .collect();
    }

    #[must_use]
    pub fn member(&self, member: &Member) -> ipc::MemberView {
        ipc::MemberView {
            user: id(&member.id.user),
            nickname: non_empty(member.nickname.as_ref()),
            avatar: self.image(member.avatar.as_ref()),
            roles: ids(&member.roles),
            timeout_until: member.timeout.filter(|end| end.get() > self.now).map(date),
        }
    }

    /// `None` for an emoji whose image cannot have an address.
    #[must_use]
    pub fn emoji(&self, emoji: &Emoji) -> Option<ipc::EmojiView> {
        Some(ipc::EmojiView {
            id: id(&emoji.id),
            name: emoji.name.clone(),
            server: match &emoji.parent {
                EmojiParent::Server { id: server } => Some(id(server)),
                EmojiParent::Detached => None,
            },
            media: self.media.handle(MediaSource::Image {
                tag: FileTag::Emojis,
                id: FileId::parse(emoji.id.as_str()).ok()?,
            }),
        })
    }

    /// Everything that the page needs at the start.
    #[must_use]
    pub fn snapshot(&self, instance: &Instance, connection: ipc::Connection) -> ipc::Snapshot {
        let mut servers: Vec<&Server> = self.state.servers().collect();
        servers.sort_by_key(|server| &server.id);
        ipc::Snapshot {
            me: id(self.state.me()),
            instance: instance.api.authority().to_owned(),
            limits: limits(instance, self.state.me(), self.now),
            connection,
            users: self.users(self.state.users()),
            servers: servers
                .into_iter()
                .map(|server| self.server(server))
                .collect(),
            channels: self
                .state
                .channels()
                .filter(|channel| is_listed(channel))
                .map(|channel| self.channel(channel))
                .collect(),
            emojis: self
                .state
                .emojis()
                .filter_map(|emoji| self.emoji(emoji))
                .collect(),
            // The caller knows them: they are not in this state.
            notifications: ipc::NotificationRules::default(),
        }
    }

    #[must_use]
    pub fn session(session: &SessionInfo, current: Option<&Id>) -> ipc::AccountSessionView {
        ipc::AccountSessionView {
            id: id(&session.id),
            name: session.name.as_str().to_owned(),
            current: current == Some(&session.id),
        }
    }

    #[must_use]
    pub fn ban(&self, ban: &ServerBan, users: &[BannedUser]) -> Option<ipc::BanView> {
        let banned = users.iter().find(|user| user.id == ban.id.user)?;
        let known = self.state.user(&banned.id).map(|user| self.user(user));
        Some(ipc::BanView {
            user: known.unwrap_or_else(|| ipc::UserView {
                id: id(&banned.id),
                username: banned.username.clone(),
                discriminator: banned.discriminator.clone(),
                display_name: None,
                avatar: self.image(banned.avatar.as_ref()),
                presence: ipc::Presence::Offline,
                status_text: None,
                relationship: ipc::Relationship::None,
                bot: false,
            }),
            reason: text(ban.reason.as_ref()),
        })
    }

    /// An invite of a server or a group that the user belongs to.
    #[must_use]
    pub fn invite(&self, invite: &Invite) -> ipc::InviteView {
        let (code_, server, creator, channel) = match invite {
            Invite::Server {
                code,
                server,
                creator,
                channel,
                ..
            } => (code, Some(server), creator, channel),
            Invite::Group {
                code,
                creator,
                channel,
                ..
            } => (code, None, creator, channel),
        };
        ipc::InviteView {
            code: code(code_),
            server: server.map(id),
            server_name: server
                .and_then(|server| self.state.server(server))
                .map(|server| server.name.clone())
                .unwrap_or_default(),
            channel_name: match self.state.channel(channel) {
                Some(Channel::TextChannel(channel)) => channel.name.clone(),
                Some(Channel::Group(group)) => group.name.clone(),
                _ => String::new(),
            },
            member_count: None,
            inviter_name: self.state.user(creator).map(|user| user.username.clone()),
        }
    }

    /// An invite before the user joins.
    #[must_use]
    pub fn invite_preview(preview: &InvitePreview) -> ipc::InviteView {
        match preview {
            InvitePreview::Server {
                code: code_,
                server_id,
                server_name,
                channel_name,
                user_name,
                member_count,
                ..
            } => ipc::InviteView {
                code: code(code_),
                server: Some(id(server_id)),
                server_name: server_name.clone(),
                channel_name: channel_name.clone(),
                member_count: u64::try_from(*member_count).ok(),
                inviter_name: Some(user_name.clone()),
            },
            InvitePreview::Group {
                code: code_,
                channel_name,
                user_name,
                ..
            } => ipc::InviteView {
                code: code(code_),
                server: None,
                server_name: String::new(),
                channel_name: channel_name.clone(),
                member_count: None,
                inviter_name: Some(user_name.clone()),
            },
        }
    }

    /// Attachment of a clear message.
    #[must_use]
    pub fn attachment(&self, file: &File) -> ipc::AttachmentView {
        let (width, height) = match file.metadata {
            FileMetadata::Image { width, height, .. } | FileMetadata::Video { width, height } => {
                (Some(width), Some(height))
            }
            _ => (None, None),
        };
        ipc::AttachmentView {
            media: self.media.handle(MediaSource::File(file.clone())),
            name: file.filename.as_str().to_owned(),
            size: file.size,
            kind: media_kind(&file.content_type),
            width,
            height,
            encrypted: false,
        }
    }

    /// A message of the instance.
    ///
    /// `local` gives the local identifier of a Stoat message. For an encrypted message, or one
    /// that nobody can read, the content and the files stay empty: they are ciphertext, and the
    /// caller puts the decrypted ones. Link previews of an encrypted conversation are dropped,
    /// because only the instance can have written them.
    #[must_use]
    pub fn message(
        &self,
        message: &Message,
        protection: ipc::Protection,
        local: impl Fn(&Id) -> ipc::MessageId,
    ) -> ipc::MessageView {
        let readable = matches!(
            protection,
            ipc::Protection::Clear | ipc::Protection::ClearInEncrypted
        );
        let mut reactions: Vec<ipc::ReactionView> = message
            .reactions
            .iter()
            .filter(|(_, users)| !users.is_empty())
            .map(|(emoji, users)| ipc::ReactionView {
                emoji: match Id::parse(emoji.as_str()) {
                    Ok(custom) => ipc::ReactionEmoji::Custom(id(&custom)),
                    Err(_) => ipc::ReactionEmoji::Unicode(emoji.as_str().to_owned()),
                },
                users: ids(users),
            })
            .collect();
        // The instance sends a map: without an order, the reactions would move at each event.
        reactions.sort_by_cached_key(|reaction| match &reaction.emoji {
            ipc::ReactionEmoji::Unicode(emoji) => emoji.clone(),
            ipc::ReactionEmoji::Custom(emoji) => emoji.to_string(),
        });
        let name = message
            .masquerade
            .as_ref()
            .and_then(|mask| mask.name.as_ref())
            .or(message.webhook.as_ref().map(|webhook| &webhook.name));
        ipc::MessageView {
            id: local(&message.id),
            channel: id(&message.channel),
            author: id(&message.author),
            masquerade_name: non_empty(name),
            content: message
                .content
                .as_ref()
                .filter(|_| readable)
                .map(|content| content.as_str().to_owned())
                .unwrap_or_default(),
            system: message.system.as_ref().map(notice),
            created_at: millis(message.id.created_at()),
            edited_at: message.edited.map(date),
            replies: message.replies.iter().map(&local).collect(),
            mentions: ids(&message.mentions),
            attachments: message
                .attachments
                .iter()
                .filter(|_| readable)
                .map(|file| self.attachment(file))
                .collect(),
            embeds: if protection == ipc::Protection::Clear {
                message.embeds.iter().filter_map(embed).collect()
            } else {
                Vec::new()
            },
            reactions,
            pinned: message.pinned.unwrap_or(false),
            protection,
            delivery: ipc::Delivery::Sent,
            expires_at: None,
        }
    }
}

/// What makes sense in a conversation without roles or settings.
fn personal(held: ipc::Abilities) -> ipc::Abilities {
    ipc::Abilities {
        send: held.send,
        attach: held.attach,
        react: held.react,
        ..ipc::Abilities::default()
    }
}

/// The type is a claim of the instance. It only chooses how the page asks for the file.
pub(crate) fn media_kind(content_type: &str) -> ipc::MediaKind {
    match content_type {
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" => {
            ipc::MediaKind::Image
        }
        other if other.starts_with("audio/") => ipc::MediaKind::Audio,
        other if other.starts_with("video/") => ipc::MediaKind::Video,
        _ => ipc::MediaKind::File,
    }
}

fn embed(embed: &Embed) -> Option<ipc::EmbedView> {
    let view = match embed {
        Embed::Website {
            url,
            title,
            description,
            site_name,
            ..
        } => ipc::EmbedView {
            title: text(title.as_ref()),
            description: text(description.as_ref()),
            url: web_address(url.as_ref()),
            site: text(site_name.as_ref()),
        },
        Embed::Text {
            url,
            title,
            description,
            ..
        } => ipc::EmbedView {
            title: text(title.as_ref()),
            description: text(description.as_ref()),
            url: web_address(url.as_ref()),
            site: None,
        },
        // The address is already in the text of the message.
        Embed::Image(_) | Embed::Video(_) | Embed::None => return None,
    };
    (view.title.is_some() || view.description.is_some()).then_some(view)
}

fn notice(system: &SystemMessage) -> ipc::SystemNotice {
    use ipc::SystemNotice as N;
    match system {
        SystemMessage::Text { content } => N::Text(content.as_str().to_owned()),
        SystemMessage::UserAdded { id: user, by } => N::MemberAdded {
            user: id(user),
            by: Some(id(by)),
        },
        SystemMessage::UserRemove { id: user, by } => N::MemberRemoved {
            user: id(user),
            by: Some(id(by)),
        },
        SystemMessage::UserJoined { id: user } => N::MemberJoined { user: id(user) },
        SystemMessage::UserLeft { id: user } => N::MemberLeft { user: id(user) },
        SystemMessage::UserKicked { id: user } => N::MemberKicked { user: id(user) },
        SystemMessage::UserBanned { id: user } => N::MemberBanned { user: id(user) },
        SystemMessage::ChannelRenamed { name, by } => N::ChannelRenamed {
            name: name.as_str().to_owned(),
            by: id(by),
        },
        SystemMessage::ChannelDescriptionChanged { by } => {
            N::ChannelDescriptionChanged { by: id(by) }
        }
        SystemMessage::ChannelIconChanged { by } => N::ChannelIconChanged { by: id(by) },
        SystemMessage::ChannelOwnershipChanged { from, to } => N::OwnerChanged {
            from: id(from),
            to: id(to),
        },
        SystemMessage::MessagePinned { by, .. } => N::MessagePinned { by: id(by) },
        SystemMessage::MessageUnpinned { by, .. } => N::MessageUnpinned { by: id(by) },
        SystemMessage::CallStarted { .. } | SystemMessage::Unknown => N::Unknown,
    }
}
