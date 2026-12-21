use serde::{Deserialize, Serialize};

use super::channels::OverrideBody;
use super::{Client, check_length};
use crate::action::HumanAction;
use crate::error::{Error, Result};
use crate::http::{Call, ServerAction};
use crate::ids::{FileId, Id};
use crate::model::{
    AuditLog, BanList, Category, Channel, Emoji, EmojiParent, FieldsMember, FieldsRole,
    FieldsServer, Invite, Member, Members, NotificationPreference, Override, Role, Server,
    ServerBan, SystemMessageChannels, Timestamp, VoiceInformation, Webhook, lossy_vec,
};
use crate::routes::Route;
use secrecy::SecretString;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CreatedServer {
    pub server: Server,
    #[serde(deserialize_with = "lossy_vec")]
    pub channels: Vec<Channel>,
}

/// A server and the channels that the user can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerWithChannels {
    pub server: Server,
    pub channels: Vec<Channel>,
}

#[derive(Debug, Default, Serialize)]
pub struct ServerEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<crate::Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<Category>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_messages: Option<SystemMessageChannels>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<Id>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<FieldsServer>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum ChannelKind {
    #[default]
    Text,
    Voice,
}

#[derive(Debug, Default, Serialize)]
pub struct NewChannel {
    #[serde(rename = "type")]
    pub kind: ChannelKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<crate::Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceInformation>,
}

#[derive(Debug, Default, Serialize)]
pub struct MemberEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<Id>>,
    /// The member cannot write before this date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Timestamp>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<FieldsMember>,
}

#[derive(Debug, Default, Serialize)]
pub struct RoleEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hoist: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<FileId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<FieldsRole>,
}

#[derive(Debug, Default, Serialize)]
pub struct WebhookEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// File uploaded with the tag `avatars`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<FileId>,
}

/// Messages to delete together with a ban.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeleteMessages {
    #[default]
    None,
    /// Messages of the last seconds, 7 days at most.
    Last(u32),
}

#[derive(Debug, Default)]
pub struct AuditLogQuery {
    pub user: Option<Id>,
    pub target: Option<Id>,
    pub before: Option<Id>,
    /// From 1 to 100.
    pub limit: Option<u8>,
}

impl Client {
    pub async fn create_server(&self, name: &str, action: &HumanAction) -> Result<CreatedServer> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        check_length(name, 1, 32, "server name length")?;
        self.get(Call::write(Route::CreateServer, &[], action).json(&Body { name })?)
            .await
    }

    pub async fn fetch_server(&self, server: &Id) -> Result<ServerWithChannels> {
        // With `include_channels`, the field `channels` holds objects instead of identifiers.
        let mut body: serde_json::Value = self
            .get(
                Call::read(Route::FetchServer, &[server.as_str()])?
                    .query("include_channels", Some(true)),
            )
            .await?;
        let malformed = || Error::InvalidResponse("server");
        let channels: Vec<Channel> = lossy_vec(
            body.get_mut("channels")
                .map(serde_json::Value::take)
                .unwrap_or_default(),
        )
        .map_err(|_| malformed())?;
        body["channels"] = channels
            .iter()
            .map(|channel| channel.id().as_str())
            .collect::<Vec<_>>()
            .into();
        let found: Server = serde_json::from_value(body).map_err(|_| malformed())?;
        if found.id != *server {
            return Err(Error::InvalidResponse("another server"));
        }
        Ok(ServerWithChannels {
            server: found,
            channels,
        })
    }

    pub async fn edit_server<'a>(
        &self,
        server: &Id,
        edit: &ServerEdit,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Server> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(Route::EditServer, &[server.as_str()], action)
                .json(edit)?
                .reason(reason),
        )
        .await
    }

    /// Deletes the server when the user owns it, leaves it otherwise. The owner needs a ticket
    /// when a second factor is active.
    pub async fn delete_or_leave_server(
        &self,
        server: &Id,
        silent: bool,
        ticket: Option<&SecretString>,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(
            Call::write(Route::DeleteServer, &[server.as_str()], action)
                .query("leave_silently", silent.then_some(true))
                .ticket(ticket),
        )
        .await
    }

    /// Marks every channel of a server as read.
    pub async fn ack_server(&self, server: &Id, action: &HumanAction) -> Result<()> {
        self.run(Call::write(Route::AckServer, &[server.as_str()], action))
            .await
    }

    pub async fn create_server_channel<'a>(
        &self,
        server: &Id,
        channel: &NewChannel,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Channel> {
        let ServerAction { action, reason } = action.into();
        check_length(&channel.name, 1, 32, "channel name length")?;
        self.get(
            Call::write(Route::CreateServerChannel, &[server.as_str()], action)
                .json(channel)?
                .reason(reason),
        )
        .await
    }

    pub async fn fetch_members(&self, server: &Id, exclude_offline: bool) -> Result<Members> {
        let mut found: Members = self
            .get(
                Call::read(Route::FetchMembers, &[server.as_str()])?
                    .query("exclude_offline", exclude_offline.then_some(true)),
            )
            .await?;
        found.members.retain(|member| member.id.server == *server);
        Ok(found)
    }

    pub async fn fetch_member(&self, server: &Id, user: &Id) -> Result<Member> {
        let member: Member = self
            .get(Call::read(
                Route::FetchMember,
                &[server.as_str(), user.as_str()],
            )?)
            .await?;
        if member.id.server != *server || member.id.user != *user {
            return Err(Error::InvalidResponse("another member"));
        }
        Ok(member)
    }

    pub async fn edit_member<'a>(
        &self,
        server: &Id,
        user: &Id,
        edit: &MemberEdit,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Member> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(Route::EditMember, &[server.as_str(), user.as_str()], action)
                .json(edit)?
                .reason(reason),
        )
        .await
    }

    pub async fn kick_member<'a>(
        &self,
        server: &Id,
        user: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(Route::KickMember, &[server.as_str(), user.as_str()], action)
                .reason(reason),
        )
        .await
    }

    /// Bans a user. `reason` is visible in the list of bans and in the audit log.
    pub async fn ban_member(
        &self,
        server: &Id,
        user: &Id,
        reason: Option<&str>,
        delete: DeleteMessages,
        action: &HumanAction,
    ) -> Result<ServerBan> {
        #[derive(Serialize)]
        struct Body<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            reason: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            delete_message_seconds: Option<u32>,
        }
        check_length(reason.unwrap_or_default(), 0, 1024, "ban reason length")?;
        let delete_message_seconds = match delete {
            DeleteMessages::None => None,
            DeleteMessages::Last(seconds) => Some(seconds.min(604_800)),
        };
        self.get(
            Call::write(Route::BanMember, &[server.as_str(), user.as_str()], action).json(
                &Body {
                    reason,
                    delete_message_seconds,
                },
            )?,
        )
        .await
    }

    pub async fn unban_member<'a>(
        &self,
        server: &Id,
        user: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(
                Route::UnbanMember,
                &[server.as_str(), user.as_str()],
                action,
            )
            .reason(reason),
        )
        .await
    }

    pub async fn fetch_bans(&self, server: &Id) -> Result<BanList> {
        self.get(Call::read(Route::FetchBans, &[server.as_str()])?)
            .await
    }

    pub async fn fetch_server_invites(&self, server: &Id) -> Result<Vec<Invite>> {
        self.list(Call::read(Route::FetchServerInvites, &[server.as_str()])?)
            .await
    }

    pub async fn create_role<'a>(
        &self,
        server: &Id,
        name: &str,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Role> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        #[derive(Deserialize)]
        struct Created {
            role: Role,
        }
        let ServerAction { action, reason } = action.into();
        check_length(name, 1, 32, "role name length")?;
        self.get(
            Call::write(Route::CreateRole, &[server.as_str()], action)
                .json(&Body { name })?
                .reason(reason),
        )
        .await
        .map(|created: Created| created.role)
    }

    pub async fn fetch_role(&self, server: &Id, role: &Id) -> Result<Role> {
        self.get(Call::read(
            Route::FetchRole,
            &[server.as_str(), role.as_str()],
        )?)
        .await
    }

    pub async fn edit_role<'a>(
        &self,
        server: &Id,
        role: &Id,
        edit: &RoleEdit,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Role> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(Route::EditRole, &[server.as_str(), role.as_str()], action)
                .json(edit)?
                .reason(reason),
        )
        .await
    }

    pub async fn delete_role<'a>(
        &self,
        server: &Id,
        role: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(Route::DeleteRole, &[server.as_str(), role.as_str()], action)
                .reason(reason),
        )
        .await
    }

    /// Orders the roles, highest first. The list must contain every role of the server.
    pub async fn edit_role_ranks<'a>(
        &self,
        server: &Id,
        ranks: &[Id],
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Server> {
        #[derive(Serialize)]
        struct Body<'a> {
            ranks: &'a [Id],
        }
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(Route::EditRoleRanks, &[server.as_str()], action)
                .json(&Body { ranks })?
                .reason(reason),
        )
        .await
    }

    pub async fn set_server_role_permissions<'a>(
        &self,
        server: &Id,
        role: &Id,
        permissions: Override,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Server> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(
                Route::SetServerRolePermissions,
                &[server.as_str(), role.as_str()],
                action,
            )
            .json(&OverrideBody { permissions })?
            .reason(reason),
        )
        .await
    }

    pub async fn set_server_default_permissions<'a>(
        &self,
        server: &Id,
        permissions: u64,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Server> {
        #[derive(Serialize)]
        struct Body {
            permissions: u64,
        }
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(
                Route::SetServerDefaultPermissions,
                &[server.as_str()],
                action,
            )
            .json(&Body { permissions })?
            .reason(reason),
        )
        .await
    }

    pub async fn fetch_audit_logs(&self, server: &Id, query: &AuditLogQuery) -> Result<AuditLog> {
        self.get(
            Call::read(Route::FetchAuditLogs, &[server.as_str()])?
                .query("user", query.user.as_ref())
                .query("target", query.target.as_ref())
                .query("before", query.before.as_ref())
                .query("limit", query.limit.map(|limit| limit.clamp(1, 100))),
        )
        .await
    }

    pub async fn fetch_server_notifications(&self, server: &Id) -> Result<NotificationPreference> {
        self.get(Call::read(
            Route::FetchServerNotifications,
            &[server.as_str()],
        )?)
        .await
    }

    pub async fn set_server_notifications(
        &self,
        server: &Id,
        preference: &NotificationPreference,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(
            Call::write(Route::SetServerNotifications, &[server.as_str()], action)
                .json(preference)?,
        )
        .await
    }

    pub async fn fetch_server_emojis(&self, server: &Id) -> Result<Vec<Emoji>> {
        self.list(Call::read(Route::FetchServerEmojis, &[server.as_str()])?)
            .await
    }

    pub async fn fetch_emoji(&self, emoji: &Id) -> Result<Emoji> {
        self.get(Call::read(Route::FetchEmoji, &[emoji.as_str()])?)
            .await
    }

    /// Creates an emoji. `file` was uploaded with the tag `emojis`.
    pub async fn create_emoji<'a>(
        &self,
        file: &FileId,
        server: &Id,
        name: &str,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Emoji> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
            parent: EmojiParent,
        }
        let ServerAction { action, reason } = action.into();
        check_emoji_name(name)?;
        let body = Body {
            name,
            parent: EmojiParent::Server { id: server.clone() },
        };
        self.get(
            Call::write(Route::CreateEmoji, &[file.as_str()], action)
                .json(&body)?
                .reason(reason),
        )
        .await
    }

    pub async fn edit_emoji<'a>(
        &self,
        emoji: &Id,
        name: &str,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Emoji> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        let ServerAction { action, reason } = action.into();
        check_emoji_name(name)?;
        self.get(
            Call::write(Route::EditEmoji, &[emoji.as_str()], action)
                .json(&Body { name })?
                .reason(reason),
        )
        .await
    }

    pub async fn delete_emoji<'a>(
        &self,
        emoji: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(Call::write(Route::DeleteEmoji, &[emoji.as_str()], action).reason(reason))
            .await
    }

    pub async fn create_webhook<'a>(
        &self,
        channel: &Id,
        name: &str,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Webhook> {
        #[derive(Serialize)]
        struct Body<'a> {
            name: &'a str,
        }
        let ServerAction { action, reason } = action.into();
        check_length(name, 1, 32, "webhook name length")?;
        self.get(
            Call::write(Route::CreateWebhook, &[channel.as_str()], action)
                .json(&Body { name })?
                .reason(reason),
        )
        .await
    }

    pub async fn fetch_webhook(&self, webhook: &Id) -> Result<Webhook> {
        self.get(Call::read(Route::FetchWebhook, &[webhook.as_str()])?)
            .await
    }

    pub async fn edit_webhook(
        &self,
        webhook: &Id,
        edit: &WebhookEdit,
        action: &HumanAction,
    ) -> Result<Webhook> {
        self.get(Call::write(Route::EditWebhook, &[webhook.as_str()], action).json(edit)?)
            .await
    }

    pub async fn delete_webhook<'a>(
        &self,
        webhook: &Id,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(Call::write(Route::DeleteWebhook, &[webhook.as_str()], action).reason(reason))
            .await
    }
}

fn check_emoji_name(name: &str) -> Result<()> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if (1..=32).contains(&name.len()) && name.chars().all(allowed) {
        Ok(())
    } else {
        Err(Error::InvalidRequest(
            "emoji name: a to z, 0 to 9 and _, 32 at most",
        ))
    }
}
