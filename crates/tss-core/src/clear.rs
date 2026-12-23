//! Orders of the user that touch neither the text of a message nor the encryption: friends,
//! profiles, groups, channels, servers, roles, invites, account sessions and read marks.

use secrecy::SecretString;
use time::OffsetDateTime;
use tss_ipc::{self as ipc, ApiError, Change, Command, ErrorCode, FriendAction, Reply};
use tss_stoat::events::ServerEvent;
use tss_stoat::media::Upload;
use tss_stoat::model::JoinedInvite;
use tss_stoat::model::{
    Category, Channel, FieldsChannel, FieldsMember, FieldsRole, FieldsServer, FieldsUser, FileTag,
    Member, Mutuals, Override, Presence, Server, Timestamp, User, UserProfile, UserStatus,
};
use tss_stoat::state::StoatState;
use tss_stoat::{
    ApiErrorKind, ChannelEdit, Client, DefaultPermissions, DeleteMessages, Error, FileId,
    HumanAction, Id, InviteCode, MemberEdit, NewChannel, NewGroup, NewInvite, ProfileEdit,
    ProfileText, RoleEdit, ServerEdit, Text,
};

use crate::account;
use crate::views::{self, Views};

pub(crate) type Result<T, E = ApiError> = std::result::Result<T, E>;

/// Gives a file that the user chose in the interface. It stays available until the order
/// succeeds, so that a failure does not lose it.
pub type Uploads<'a> = &'a (dyn Fn(&ipc::UploadId) -> Option<Upload> + Send + Sync);

/// What an order needs.
pub struct Orders<'a> {
    pub client: &'a Client,
    /// Views of the state at the time of the click.
    pub views: Views<'a>,
    pub uploads: Uploads<'a>,
    /// Session of this program. Unknown when the user pasted a token.
    pub session: Option<&'a Id>,
    pub action: &'a HumanAction,
}

/// The answer for the page, and what the program learned on the way.
#[derive(Debug)]
pub struct Done {
    pub reply: Reply,
    /// The caller must apply it to its state before it sends the reply. Otherwise a later event
    /// about one of these objects changes nothing.
    pub learned: Learned,
}

impl From<Reply> for Done {
    fn from(reply: Reply) -> Self {
        Self {
            reply,
            learned: Learned::default(),
        }
    }
}

/// Objects of an answer that no event repeats, or that an event could bring too late.
#[derive(Debug, Default)]
pub struct Learned {
    pub users: Vec<User>,
    pub servers: Vec<(Server, Vec<Channel>)>,
    pub channels: Vec<Channel>,
    pub members: Vec<Member>,
    /// The user accepted the new terms of the instance.
    pub policies_accepted: bool,
}

impl Learned {
    /// Adds the objects. A server or a channel that is already there stays: events came since.
    pub fn apply(&self, state: &mut StoatState) {
        state.add_users(self.users.iter().cloned());
        for (server, channels) in &self.servers {
            if state.server(&server.id).is_none() {
                state.apply(&ServerEvent::ServerCreate {
                    server: Box::new(server.clone()),
                    channels: channels.clone(),
                    emojis: Vec::new(),
                });
            }
        }
        for channel in &self.channels {
            if state.channel(channel.id()).is_none() {
                state.add_channel(channel.clone());
            }
        }
        state.add_members(self.members.iter().cloned());
        if self.policies_accepted {
            state.accept_policies();
        }
    }
}

pub(crate) fn failed(error: Error) -> ApiError {
    views::error(&error)
}

fn bad_request<T>(_: T) -> ApiError {
    ErrorCode::BadRequest.into()
}

pub(crate) fn stoat(id: &impl std::fmt::Display) -> Result<Id> {
    Id::parse(id.to_string()).map_err(bad_request)
}

pub(crate) fn stoat_all<T: std::fmt::Display>(ids: &[T]) -> Result<Vec<Id>> {
    ids.iter().map(stoat).collect()
}

fn invite_code(code: &ipc::InviteCode) -> Result<InviteCode> {
    InviteCode::parse(code.as_str()).map_err(bad_request)
}

/// Splits a change: the new value, and the field to remove. An empty text removes the field.
fn text_change<F>(change: Change<String>, field: F, remove: &mut Vec<F>) -> Option<String> {
    match change {
        Change::Set(text) if !text.is_empty() => Some(text),
        Change::Keep => None,
        Change::Set(_) | Change::Clear => {
            remove.push(field);
            None
        }
    }
}

fn allow_only(value: ipc::PermissionOverride) -> Result<u64> {
    // Stoat stores no refusal here. Dropping it in silence would give more than the user said.
    if value.deny == 0 {
        Ok(value.allow)
    } else {
        Err(ErrorCode::BadRequest.into())
    }
}

const fn override_of(value: ipc::PermissionOverride) -> Override {
    Override {
        allow: value.allow,
        deny: value.deny,
    }
}

impl Orders<'_> {
    /// Runs one order. An order that belongs to another module answers `Unsupported`.
    pub async fn run(&self, command: Command) -> Result<Done> {
        match command {
            Command::ListAccountSessions
            | Command::RevokeAccountSession { .. }
            | Command::RevokeOtherAccountSessions { .. } => self.account(command).await,
            Command::GetAccount
            | Command::ChangeUsername { .. }
            | Command::ChangeEmail { .. }
            | Command::ChangePassword { .. }
            | Command::BeginTotp { .. }
            | Command::ConfirmTotp { .. }
            | Command::DisableTotp { .. }
            | Command::ShowRecoveryCodes { .. }
            | Command::RenewRecoveryCodes { .. } => self.own_account(command).await,
            Command::MarkRead { channel } => self.mark_read(&channel).await,
            Command::AddFriendByName { .. }
            | Command::Friend { .. }
            | Command::OpenDirect { .. }
            | Command::FetchProfile { .. }
            | Command::EditProfile { .. } => self.people(command).await,
            Command::CreateGroup { .. }
            | Command::AddGroupMember { .. }
            | Command::RemoveGroupMember { .. }
            | Command::CloseChannel { .. }
            | Command::EditChannel { .. }
            | Command::CreateServerChannel { .. } => self.channels(command).await,
            Command::CreateServer { .. }
            | Command::EditServer { .. }
            | Command::LeaveServer { .. }
            | Command::CreateRole { .. }
            | Command::EditRole { .. }
            | Command::DeleteRole { .. }
            | Command::SetPermissions { .. } => self.servers(command).await,
            Command::FetchMembers { .. }
            | Command::EditMember { .. }
            | Command::KickMember { .. }
            | Command::BanMember { .. }
            | Command::UnbanMember { .. }
            | Command::ListBans { .. } => self.members(command).await,
            Command::CreateInvite { .. }
            | Command::ListInvites { .. }
            | Command::DeleteInvite { .. }
            | Command::PreviewInvite { .. }
            | Command::JoinInvite { .. } => self.invites(command).await,
            other => self.administration(other).await,
        }
    }

    /// Publishes a file of the user and gives its identifier.
    pub(crate) async fn publish(
        &self,
        change: &Change<ipc::UploadId>,
        tag: FileTag,
    ) -> Result<Option<FileId>> {
        let Change::Set(upload) = change else {
            return Ok(None);
        };
        let file = (self.uploads)(upload).ok_or(ErrorCode::NotFound)?;
        self.client
            .upload_file(&tag, &file, None, self.action)
            .await
            .map(Some)
            .map_err(failed)
    }

    /// Makes a reply with a state that already holds the new objects.
    fn reply(&self, learned: Learned, make: impl FnOnce(&Views<'_>) -> Reply) -> Done {
        let mut state = self.views.state.clone();
        learned.apply(&mut state);
        Done {
            reply: make(&Views {
                state: &state,
                ..self.views
            }),
            learned,
        }
    }

    fn new_channel(&self, channel: Channel) -> Done {
        let learned = Learned {
            channels: vec![channel.clone()],
            ..Learned::default()
        };
        self.reply(learned, |views| {
            Reply::Channel(Box::new(views.channel(&channel)))
        })
    }

    async fn account(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::ListAccountSessions => {
                let sessions = client.fetch_sessions().await.map_err(failed)?;
                let views = sessions
                    .iter()
                    .map(|session| Views::session(session, self.session))
                    .collect();
                return Ok(Reply::AccountSessions(views).into());
            }
            Command::RevokeAccountSession {
                session,
                method,
                code,
            } => {
                let session = stoat(&session)?;
                let ticket = self.ticket(method, &code).await?;
                client.revoke_session(&session, &ticket, action).await
            }
            Command::RevokeOtherAccountSessions { method, code } => {
                let ticket = self.ticket(method, &code).await?;
                client.revoke_other_sessions(&ticket, action).await
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    /// Proves to the instance that the user is the owner of the account.
    pub(crate) async fn ticket(
        &self,
        method: ipc::MfaMethod,
        code: &ipc::SecretInput,
    ) -> Result<SecretString> {
        self.client
            .create_mfa_ticket(&account::answer(method, code), self.action)
            .await
            .map_err(account::written)
    }

    async fn mark_read(&self, channel: &ipc::ChannelId) -> Result<Done> {
        let channel = stoat(channel)?;
        let state = self.views.state;
        let last = state
            .channel(&channel)
            .ok_or(ErrorCode::NotFound)?
            .last_message_id();
        let mentioned = state
            .unread(&channel)
            .is_some_and(|unread| !unread.mentions.is_empty());
        if let Some(last) = last.filter(|_| mentioned || state.is_unread(&channel)) {
            self.client
                .ack_message(&channel, last, self.action)
                .await
                .map_err(failed)?;
        }
        Ok(Reply::Done.into())
    }

    async fn people(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        let user = match command {
            Command::AddFriendByName { username } => {
                client.send_friend_request(username.trim(), action).await
            }
            Command::Friend { user, action: wish } => {
                let user = stoat(&user)?;
                match wish {
                    FriendAction::Add => client.accept_friend(&user, action).await,
                    FriendAction::Remove => client.remove_friend(&user, action).await,
                    FriendAction::Block => client.block_user(&user, action).await,
                    FriendAction::Unblock => client.unblock_user(&user, action).await,
                }
            }
            Command::OpenDirect { user } => {
                let channel = client
                    .open_dm(&stoat(&user)?, action)
                    .await
                    .map_err(failed)?;
                return Ok(self.new_channel(channel));
            }
            Command::FetchProfile { user } => return self.profile(&stoat(&user)?).await,
            Command::EditProfile {
                display_name,
                bio,
                status_text,
                presence,
                avatar,
            } => {
                let mut remove = Vec::new();
                let status = UserStatus {
                    text: text_change(status_text, FieldsUser::StatusText, &mut remove)
                        .map(Text::from),
                    presence: presence.map(own_presence).transpose()?,
                };
                let bio = text_change(bio, FieldsUser::ProfileContent, &mut remove);
                if avatar == Change::Clear {
                    remove.push(FieldsUser::Avatar);
                }
                let edit = ProfileEdit {
                    display_name: text_change(display_name, FieldsUser::DisplayName, &mut remove),
                    status: (status != UserStatus::default()).then_some(status),
                    profile: bio.map(|bio| ProfileText {
                        content: Some(bio.into()),
                        ..ProfileText::default()
                    }),
                    avatar: self.publish(&avatar, FileTag::Avatars).await?,
                    remove,
                    ..ProfileEdit::default()
                };
                client.edit_self(&edit, action).await
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Done {
            reply: Reply::Done,
            learned: Learned {
                users: vec![user],
                ..Learned::default()
            },
        })
    }

    async fn profile(&self, user: &Id) -> Result<Done> {
        // The instance hides the profile of a stranger. The page then shows the name only.
        fn or_hidden<T: Default>(result: Result<T, Error>) -> Result<T> {
            match result {
                Err(Error::Api {
                    kind: ApiErrorKind::MissingPermission(_),
                    ..
                }) => Ok(T::default()),
                other => other.map_err(failed),
            }
        }
        let client = self.client;
        let mutuals = async {
            if user == client.user_id() {
                Ok(Mutuals::default())
            } else {
                client.fetch_mutual(user).await
            }
        };
        let (user, profile, mutuals) =
            tokio::join!(client.fetch_user(user), client.fetch_profile(user), mutuals);
        let user = user.map_err(failed)?;
        let profile: UserProfile = or_hidden(profile)?;
        let view = self.views.profile(&user, &profile, &or_hidden(mutuals)?);
        Ok(Done {
            reply: Reply::Profile(Box::new(view)),
            learned: Learned {
                users: vec![user],
                ..Learned::default()
            },
        })
    }

    async fn channels(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::CreateGroup { name, members } => {
                let group = NewGroup {
                    name,
                    description: None,
                    users: stoat_all(&members)?,
                };
                let channel = client.create_group(&group, action).await.map_err(failed)?;
                return Ok(self.new_channel(channel));
            }
            Command::CreateServerChannel { server, name } => {
                let channel = NewChannel {
                    name,
                    ..NewChannel::default()
                };
                let channel = client
                    .create_server_channel(&stoat(&server)?, &channel, action)
                    .await
                    .map_err(failed)?;
                return Ok(self.new_channel(channel));
            }
            Command::AddGroupMember { channel, user } => {
                client
                    .add_group_member(&stoat(&channel)?, &stoat(&user)?, action)
                    .await
            }
            Command::RemoveGroupMember { channel, user } => {
                client
                    .remove_group_member(&stoat(&channel)?, &stoat(&user)?, action)
                    .await
            }
            Command::CloseChannel { channel } => {
                client
                    .delete_channel(&stoat(&channel)?, false, action)
                    .await
            }
            Command::EditChannel {
                channel,
                name,
                description,
                icon,
                nsfw,
            } => {
                let channel = stoat(&channel)?;
                let mut remove = Vec::new();
                if icon == Change::Clear {
                    remove.push(FieldsChannel::Icon);
                }
                let edit = ChannelEdit {
                    name,
                    description: text_change(description, FieldsChannel::Description, &mut remove)
                        .map(Text::from),
                    icon: self.publish(&icon, FileTag::Icons).await?,
                    nsfw,
                    remove,
                    ..ChannelEdit::default()
                };
                client.edit_channel(&channel, &edit, action).await.map(drop)
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    /// A server that the user has just created or joined.
    async fn new_server(&self, server: Server, channels: Vec<Channel>) -> Done {
        // No event brings the own membership, and without it the user seems to have no right.
        // The order has succeeded, so a failure here must not look like a failure of the order.
        let member = self
            .client
            .fetch_member(&server.id, self.client.user_id())
            .await
            .ok();
        let learned = Learned {
            servers: vec![(server.clone(), channels)],
            members: member.into_iter().collect(),
            ..Learned::default()
        };
        self.reply(learned, |views| {
            Reply::Server(Box::new(views.server(&server)))
        })
    }

    async fn servers(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::CreateServer { name } => {
                let created = client.create_server(&name, action).await.map_err(failed)?;
                return Ok(self.new_server(created.server, created.channels).await);
            }
            Command::EditServer {
                server,
                name,
                description,
                icon,
                categories,
            } => {
                let server = stoat(&server)?;
                let mut remove = Vec::new();
                if icon == Change::Clear {
                    remove.push(FieldsServer::Icon);
                }
                let categories = categories
                    .map(|all| all.into_iter().map(category).collect::<Result<_>>())
                    .transpose()?;
                let edit = ServerEdit {
                    name,
                    description: text_change(description, FieldsServer::Description, &mut remove)
                        .map(Text::from),
                    icon: self.publish(&icon, FileTag::Icons).await?,
                    categories,
                    remove,
                    ..ServerEdit::default()
                };
                client.edit_server(&server, &edit, action).await.map(drop)
            }
            Command::LeaveServer { server } => {
                client
                    .delete_or_leave_server(&stoat(&server)?, false, None, action)
                    .await
            }
            Command::CreateRole { server, name } => {
                let role = client
                    .create_role(&stoat(&server)?, &name, action)
                    .await
                    .map_err(failed)?;
                return Ok(Reply::Role(self.views.role(&role)).into());
            }
            Command::EditRole {
                server,
                role,
                name,
                colour,
                hoist,
            } => {
                let mut remove = Vec::new();
                let edit = RoleEdit {
                    name,
                    colour: text_change(colour, FieldsRole::Colour, &mut remove),
                    hoist,
                    remove,
                    ..RoleEdit::default()
                };
                client
                    .edit_role(&stoat(&server)?, &stoat(&role)?, &edit, action)
                    .await
                    .map(drop)
            }
            Command::DeleteRole { server, role } => {
                client
                    .delete_role(&stoat(&server)?, &stoat(&role)?, action)
                    .await
            }
            Command::SetPermissions { target, value } => {
                return self.set_permissions(target, value).await;
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    async fn set_permissions(
        &self,
        target: ipc::PermissionTarget,
        value: ipc::PermissionOverride,
    ) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match target {
            ipc::PermissionTarget::ServerDefault(server) => client
                .set_server_default_permissions(&stoat(&server)?, allow_only(value)?, action)
                .await
                .map(drop),
            ipc::PermissionTarget::ServerRole(server, role) => client
                .set_server_role_permissions(
                    &stoat(&server)?,
                    &stoat(&role)?,
                    override_of(value),
                    action,
                )
                .await
                .map(drop),
            ipc::PermissionTarget::ChannelDefault(channel) => {
                let channel = stoat(&channel)?;
                let permissions = match self.views.state.channel(&channel) {
                    Some(Channel::TextChannel(_)) => DefaultPermissions::ServerChannel {
                        permissions: override_of(value),
                    },
                    Some(Channel::Group(_)) => DefaultPermissions::Group {
                        permissions: allow_only(value)?,
                    },
                    Some(_) => return Err(ErrorCode::BadRequest.into()),
                    None => return Err(ErrorCode::NotFound.into()),
                };
                client
                    .set_channel_default_permissions(&channel, permissions, action)
                    .await
                    .map(drop)
            }
            ipc::PermissionTarget::ChannelRole(channel, role) => client
                .set_channel_role_permissions(
                    &stoat(&channel)?,
                    &stoat(&role)?,
                    override_of(value),
                    action,
                )
                .await
                .map(drop),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    async fn members(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::FetchMembers { server } => {
                let found = client
                    .fetch_members(&stoat(&server)?, false)
                    .await
                    .map_err(failed)?;
                let page = ipc::MemberPage {
                    members: found.members.iter().map(|m| self.views.member(m)).collect(),
                    users: self.views.users(&found.users),
                };
                return Ok(Done {
                    reply: Reply::Members(page),
                    learned: Learned {
                        users: found.users,
                        members: found.members,
                        ..Learned::default()
                    },
                });
            }
            Command::ListBans { server } => {
                let found = client.fetch_bans(&stoat(&server)?).await.map_err(failed)?;
                let bans = found
                    .bans
                    .iter()
                    .filter_map(|ban| self.views.ban(ban, &found.users))
                    .collect();
                return Ok(Reply::Bans(bans).into());
            }
            Command::EditMember {
                server,
                user,
                nickname,
                roles,
                timeout_until,
            } => {
                let mut remove = Vec::new();
                let timeout = match timeout_until {
                    Change::Keep => None,
                    Change::Clear => {
                        remove.push(FieldsMember::Timeout);
                        None
                    }
                    Change::Set(end) => Some(timestamp(end)?),
                };
                let edit = MemberEdit {
                    nickname: text_change(nickname, FieldsMember::Nickname, &mut remove),
                    roles: roles.map(|roles| stoat_all(&roles)).transpose()?,
                    timeout,
                    remove,
                    ..MemberEdit::default()
                };
                client
                    .edit_member(&stoat(&server)?, &stoat(&user)?, &edit, action)
                    .await
                    .map(drop)
            }
            Command::KickMember { server, user } => {
                client
                    .kick_member(&stoat(&server)?, &stoat(&user)?, action)
                    .await
            }
            Command::BanMember {
                server,
                user,
                reason,
            } => client
                .ban_member(
                    &stoat(&server)?,
                    &stoat(&user)?,
                    reason.as_deref().filter(|reason| !reason.is_empty()),
                    DeleteMessages::None,
                    action,
                )
                .await
                .map(drop),
            Command::UnbanMember { server, user } => {
                client
                    .unban_member(&stoat(&server)?, &stoat(&user)?, action)
                    .await
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    async fn invites(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        Ok(match command {
            Command::CreateInvite { channel } => {
                let invite = client
                    .create_invite(&stoat(&channel)?, &NewInvite::default(), action)
                    .await
                    .map_err(failed)?;
                Reply::Invite(self.views.invite(&invite)).into()
            }
            Command::ListInvites { server } => {
                let invites = client
                    .fetch_server_invites(&stoat(&server)?)
                    .await
                    .map_err(failed)?;
                Reply::Invites(invites.iter().map(|i| self.views.invite(i)).collect()).into()
            }
            Command::DeleteInvite { code } => {
                client
                    .delete_invite(&invite_code(&code)?, action)
                    .await
                    .map_err(failed)?;
                Reply::Done.into()
            }
            Command::PreviewInvite { code } => {
                let preview = client
                    .fetch_invite(&invite_code(&code)?)
                    .await
                    .map_err(failed)?;
                Reply::Invite(Views::invite_preview(&preview)).into()
            }
            Command::JoinInvite { code } => {
                match client
                    .join_invite(&invite_code(&code)?, action)
                    .await
                    .map_err(failed)?
                {
                    JoinedInvite::Server { server, channels } => {
                        self.new_server(server, channels).await
                    }
                    JoinedInvite::Group { channel, users } => {
                        let mut done = self.new_channel(channel);
                        done.learned.users = users;
                        done
                    }
                }
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        })
    }
}

fn own_presence(presence: ipc::Presence) -> Result<Presence> {
    Ok(match presence {
        ipc::Presence::Online => Presence::Online,
        ipc::Presence::Idle => Presence::Idle,
        ipc::Presence::Focus => Presence::Focus,
        ipc::Presence::Busy => Presence::Busy,
        ipc::Presence::Invisible => Presence::Invisible,
        // Nobody chooses to be offline: "invisible" does that.
        ipc::Presence::Offline => return Err(ErrorCode::BadRequest.into()),
    })
}

fn category(view: ipc::CategoryView) -> Result<Category> {
    Ok(Category {
        id: view.id.to_string(),
        title: view.title,
        channels: stoat_all(&view.channels)?,
    })
}

fn timestamp(date: ipc::TimestampMs) -> Result<Timestamp> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(date) * 1_000_000)
        .map(Timestamp::from)
        .map_err(bad_request)
}
