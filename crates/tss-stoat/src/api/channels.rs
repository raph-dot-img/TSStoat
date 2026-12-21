use serde::Serialize;

use super::{Client, check_length};
use crate::action::HumanAction;
use crate::error::{Error, Result};
use crate::http::{Call, ServerAction};
use crate::ids::{FileId, Id, InviteCode};
use crate::model::{
    Channel, FieldsChannel, Invite, InvitePreview, JoinedInvite, NotificationPreference, Override,
    Timestamp, User, VoiceInformation, Webhook,
};
use crate::routes::Route;

/// Changes to a group or a server channel.
#[derive(Debug, Default, Serialize)]
pub struct ChannelEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<crate::Text>,
    /// New owner of a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<Id>,
    /// File uploaded with the tag `icons`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceInformation>,
    /// Seconds, from 0 to 21 600.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slowmode: Option<u64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<FieldsChannel>,
}

#[derive(Debug, Default, Serialize)]
pub struct NewGroup {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<crate::Text>,
    /// The other members. They must be friends of the user.
    pub users: Vec<Id>,
}

#[derive(Debug, Default, Serialize)]
pub struct NewInvite {
    /// From 1 to 100 uses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_uses: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires: Option<Timestamp>,
}

/// Default permissions: one value for a group, an override for a server channel.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(untagged)]
pub enum DefaultPermissions {
    Group { permissions: u64 },
    ServerChannel { permissions: Override },
}

#[derive(Serialize)]
pub(crate) struct OverrideBody {
    pub(crate) permissions: Override,
}

impl Client {
    pub async fn fetch_channel(&self, channel: &Id) -> Result<Channel> {
        let found: Channel = self
            .get(Call::read(Route::FetchChannel, &[channel.as_str()])?)
            .await?;
        if found.id() != channel {
            return Err(Error::InvalidResponse("another channel"));
        }
        Ok(found)
    }

    pub async fn edit_channel<'a>(
        &self,
        channel: &Id,
        edit: &ChannelEdit,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Channel> {
        let ServerAction { action, reason } = action.into();
        if let Some(name) = &edit.name {
            check_length(name, 1, 32, "channel name length")?;
        }
        self.get(
            Call::write(Route::EditChannel, &[channel.as_str()], action)
                .json(edit)?
                .reason(reason),
        )
        .await
    }

    /// Closes a direct message, leaves a group or deletes a server channel.
    /// `silent` hides the departure message of a group.
    pub async fn delete_channel<'a>(
        &self,
        channel: &Id,
        silent: bool,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(
            Call::write(Route::DeleteChannel, &[channel.as_str()], action)
                .query("leave_silently", silent.then_some(true))
                .reason(reason),
        )
        .await
    }

    pub async fn create_group(&self, group: &NewGroup, action: &HumanAction) -> Result<Channel> {
        check_length(&group.name, 1, 32, "group name length")?;
        if group.users.len() > 49 {
            return Err(Error::InvalidRequest(
                "a new group accepts 49 other members at most",
            ));
        }
        self.get(Call::write(Route::CreateGroup, &[], action).json(group)?)
            .await
    }

    pub async fn fetch_group_members(&self, group: &Id) -> Result<Vec<User>> {
        self.list(Call::read(Route::FetchGroupMembers, &[group.as_str()])?)
            .await
    }

    pub async fn add_group_member(
        &self,
        group: &Id,
        user: &Id,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::AddGroupMember,
            &[group.as_str(), user.as_str()],
            action,
        ))
        .await
    }

    pub async fn remove_group_member(
        &self,
        group: &Id,
        user: &Id,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(
            Route::RemoveGroupMember,
            &[group.as_str(), user.as_str()],
            action,
        ))
        .await
    }

    pub async fn set_channel_role_permissions<'a>(
        &self,
        channel: &Id,
        role: &Id,
        permissions: Override,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Channel> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(
                Route::SetChannelRolePermissions,
                &[channel.as_str(), role.as_str()],
                action,
            )
            .json(&OverrideBody { permissions })?
            .reason(reason),
        )
        .await
    }

    pub async fn set_channel_default_permissions<'a>(
        &self,
        channel: &Id,
        permissions: DefaultPermissions,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Channel> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(
                Route::SetChannelDefaultPermissions,
                &[channel.as_str()],
                action,
            )
            .json(&permissions)?
            .reason(reason),
        )
        .await
    }

    pub async fn fetch_channel_notifications(
        &self,
        channel: &Id,
    ) -> Result<NotificationPreference> {
        self.get(Call::read(
            Route::FetchChannelNotifications,
            &[channel.as_str()],
        )?)
        .await
    }

    pub async fn set_channel_notifications(
        &self,
        channel: &Id,
        preference: &NotificationPreference,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(
            Call::write(Route::SetChannelNotifications, &[channel.as_str()], action)
                .json(preference)?,
        )
        .await
    }

    pub async fn create_invite<'a>(
        &self,
        channel: &Id,
        invite: &NewInvite,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<Invite> {
        let ServerAction { action, reason } = action.into();
        self.get(
            Call::write(Route::CreateInvite, &[channel.as_str()], action)
                .json(invite)?
                .reason(reason),
        )
        .await
    }

    pub async fn fetch_invite(&self, code: &InviteCode) -> Result<InvitePreview> {
        self.get(Call::read(Route::FetchInvite, &[code.as_str()])?)
            .await
    }

    pub async fn join_invite(
        &self,
        code: &InviteCode,
        action: &HumanAction,
    ) -> Result<JoinedInvite> {
        self.get(Call::write(Route::JoinInvite, &[code.as_str()], action))
            .await
    }

    pub async fn delete_invite<'a>(
        &self,
        code: &InviteCode,
        action: impl Into<ServerAction<'a>>,
    ) -> Result<()> {
        let ServerAction { action, reason } = action.into();
        self.run(Call::write(Route::DeleteInvite, &[code.as_str()], action).reason(reason))
            .await
    }

    pub async fn fetch_webhooks(&self, channel: &Id) -> Result<Vec<Webhook>> {
        self.list(Call::read(Route::FetchWebhooks, &[channel.as_str()])?)
            .await
    }
}
