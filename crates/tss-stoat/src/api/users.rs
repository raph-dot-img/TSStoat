use serde::{Deserialize, Serialize};

use super::{Client, check_length};
use crate::action::HumanAction;
use crate::error::{Error, Result};
use crate::http::Call;
use crate::ids::{FileId, Id};
use crate::model::{Channel, FieldsUser, Mutuals, ReportedContent, User, UserProfile, UserStatus};
use crate::routes::Route;

/// Changes to the own profile. An absent field stays as it is; `remove` empties a field.
#[derive(Debug, Default, Serialize)]
pub struct ProfileEdit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    /// File uploaded with the tag `avatars`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<UserStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileText>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<FieldsUser>,
}

#[derive(Debug, Default, Serialize)]
pub struct ProfileText {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<crate::Text>,
    /// File uploaded with the tag `backgrounds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<FileId>,
}

impl Client {
    pub async fn fetch_self(&self) -> Result<User> {
        self.get(Call::read(Route::FetchSelf, &[])?).await
    }

    pub async fn fetch_user(&self, user: &Id) -> Result<User> {
        let found: User = self
            .get(Call::read(Route::FetchUser, &[user.as_str()])?)
            .await?;
        if found.id != *user {
            return Err(Error::InvalidResponse("another user"));
        }
        Ok(found)
    }

    pub async fn edit_self(&self, edit: &ProfileEdit, action: &HumanAction) -> Result<User> {
        self.get(Call::write(Route::EditUser, &["@me"], action).json(edit)?)
            .await
    }

    pub async fn fetch_user_flags(&self, user: &Id) -> Result<u32> {
        #[derive(Deserialize)]
        struct Flags {
            flags: i32,
        }
        self.get(Call::read(Route::FetchUserFlags, &[user.as_str()])?)
            .await
            .map(|flags: Flags| flags.flags.cast_unsigned())
    }

    pub async fn fetch_profile(&self, user: &Id) -> Result<UserProfile> {
        self.get(Call::read(Route::FetchProfile, &[user.as_str()])?)
            .await
    }

    pub async fn fetch_mutual(&self, user: &Id) -> Result<Mutuals> {
        self.get(Call::read(Route::FetchMutual, &[user.as_str()])?)
            .await
    }

    pub async fn fetch_dms(&self) -> Result<Vec<Channel>> {
        self.list(Call::read(Route::FetchDms, &[])?).await
    }

    /// Returns the direct message channel with a user. The server creates it when it does not
    /// exist, so the call needs an action of the user.
    pub async fn open_dm(&self, user: &Id, action: &HumanAction) -> Result<Channel> {
        let channel: Channel = self
            .get(Call::write(Route::OpenDm, &[user.as_str()], action))
            .await?;
        if !channel.recipients().contains(user) {
            return Err(Error::InvalidResponse("channel of another user"));
        }
        Ok(channel)
    }

    /// Sends a friend request to `name#0000`.
    pub async fn send_friend_request(&self, name: &str, action: &HumanAction) -> Result<User> {
        #[derive(Serialize)]
        struct Body<'a> {
            username: &'a str,
        }
        if !name
            .split_once('#')
            .is_some_and(|(name, tag)| !name.is_empty() && !tag.is_empty())
        {
            return Err(Error::InvalidRequest(
                "a name and its number are necessary, as name#0000",
            ));
        }
        self.get(Call::write(Route::SendFriendRequest, &[], action).json(&Body { username: name })?)
            .await
    }

    /// Accepts a friend request, or sends one to a known user.
    pub async fn accept_friend(&self, user: &Id, action: &HumanAction) -> Result<User> {
        self.get(Call::write(Route::AcceptFriend, &[user.as_str()], action))
            .await
    }

    /// Removes a friend, refuses a request, or cancels a request.
    pub async fn remove_friend(&self, user: &Id, action: &HumanAction) -> Result<User> {
        self.get(Call::write(Route::RemoveFriend, &[user.as_str()], action))
            .await
    }

    pub async fn block_user(&self, user: &Id, action: &HumanAction) -> Result<User> {
        self.get(Call::write(Route::BlockUser, &[user.as_str()], action))
            .await
    }

    pub async fn unblock_user(&self, user: &Id, action: &HumanAction) -> Result<User> {
        self.get(Call::write(Route::UnblockUser, &[user.as_str()], action))
            .await
    }

    /// Reports content to the moderators of the instance. `context` is sent in the clear.
    pub async fn report_content(
        &self,
        content: &ReportedContent,
        context: &str,
        action: &HumanAction,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            content: &'a ReportedContent,
            additional_context: &'a str,
        }
        check_length(context, 0, 1000, "report context length")?;
        self.run(Call::write(Route::ReportContent, &[], action).json(&Body {
            content,
            additional_context: context,
        })?)
        .await
    }
}
