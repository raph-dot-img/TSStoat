//! Every route that this client can call. A test compares the list with the frozen OpenAPI
//! specification and with `docs/API_COVERAGE.md`.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

macro_rules! routes {
    ($($name:ident = $method:ident $path:literal;)+) => {
        /// A route of the API, with its path template.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Route { $($name,)+ }

        impl Route {
            pub const ALL: &'static [Route] = &[$(Route::$name,)+];

            pub fn method(self) -> Method {
                match self { $(Self::$name => Method::$method,)+ }
            }

            pub fn template(self) -> &'static str {
                match self { $(Self::$name => $path,)+ }
            }
        }
    };
}

routes! {
    Root = Get "/";
    FetchSelf = Get "/users/@me";
    FetchUser = Get "/users/{target}";
    EditUser = Patch "/users/{target}";
    FetchUserFlags = Get "/users/{target}/flags";
    ChangeUsername = Patch "/users/@me/username";
    DefaultAvatar = Get "/users/{target}/default_avatar";
    FetchProfile = Get "/users/{target}/profile";
    FetchDms = Get "/users/dms";
    OpenDm = Get "/users/{target}/dm";
    FetchMutual = Get "/users/{target}/mutual";
    AcceptFriend = Put "/users/{target}/friend";
    RemoveFriend = Delete "/users/{target}/friend";
    BlockUser = Put "/users/{target}/block";
    UnblockUser = Delete "/users/{target}/block";
    SendFriendRequest = Post "/users/friend";
    AckMessage = Put "/channels/{target}/ack/{message}";
    FetchChannel = Get "/channels/{target}";
    DeleteChannel = Delete "/channels/{target}";
    EditChannel = Patch "/channels/{target}";
    FetchGroupMembers = Get "/channels/{target}/members";
    CreateInvite = Post "/channels/{target}/invites";
    FetchMessages = Get "/channels/{target}/messages";
    SendMessage = Post "/channels/{target}/messages";
    SearchMessages = Post "/channels/{target}/search";
    PinMessage = Post "/channels/{target}/messages/{msg}/pin";
    UnpinMessage = Delete "/channels/{target}/messages/{msg}/pin";
    FetchMessage = Get "/channels/{target}/messages/{msg}";
    DeleteMessage = Delete "/channels/{target}/messages/{msg}";
    EditMessage = Patch "/channels/{target}/messages/{msg}";
    BulkDeleteMessages = Delete "/channels/{target}/messages/bulk";
    CreateGroup = Post "/channels/create";
    AddGroupMember = Put "/channels/{group_id}/recipients/{member_id}";
    RemoveGroupMember = Delete "/channels/{group_id}/recipients/{member_id}";
    SetChannelRolePermissions = Put "/channels/{target}/permissions/{role_id}";
    SetChannelDefaultPermissions = Put "/channels/{target}/permissions/default";
    AddReaction = Put "/channels/{target}/messages/{msg}/reactions/{emoji}";
    RemoveReaction = Delete "/channels/{target}/messages/{msg}/reactions/{emoji}";
    ClearReactions = Delete "/channels/{target}/messages/{msg}/reactions";
    FetchWebhooks = Get "/channels/{channel_id}/webhooks";
    CreateWebhook = Post "/channels/{channel_id}/webhooks";
    FetchChannelNotifications = Get "/channels/{target}/notifications";
    SetChannelNotifications = Put "/channels/{target}/notifications";
    CreateServer = Post "/servers/create";
    FetchServer = Get "/servers/{target}";
    DeleteServer = Delete "/servers/{target}";
    EditServer = Patch "/servers/{target}";
    AckServer = Put "/servers/{target}/ack";
    CreateServerChannel = Post "/servers/{server}/channels";
    FetchMembers = Get "/servers/{target}/members";
    FetchMember = Get "/servers/{server_id}/members/{member_id}";
    KickMember = Delete "/servers/{server_id}/members/{member_id}";
    EditMember = Patch "/servers/{server_id}/members/{member_id}";
    BanMember = Put "/servers/{server}/bans/{target}";
    UnbanMember = Delete "/servers/{server}/bans/{target}";
    FetchBans = Get "/servers/{target}/bans";
    FetchServerInvites = Get "/servers/{target}/invites";
    CreateRole = Post "/servers/{target}/roles";
    FetchRole = Get "/servers/{target}/roles/{role_id}";
    DeleteRole = Delete "/servers/{target}/roles/{role_id}";
    EditRole = Patch "/servers/{target}/roles/{role_id}";
    SetServerRolePermissions = Put "/servers/{target}/permissions/{role_id}";
    SetServerDefaultPermissions = Put "/servers/{target}/permissions/default";
    FetchServerEmojis = Get "/servers/{target}/emojis";
    EditRoleRanks = Patch "/servers/{target}/roles/ranks";
    FetchAuditLogs = Get "/servers/{target}/audit_logs";
    FetchServerNotifications = Get "/servers/{target}/notifications";
    SetServerNotifications = Put "/servers/{target}/notifications";
    FetchInvite = Get "/invites/{target}";
    JoinInvite = Post "/invites/{target}";
    DeleteInvite = Delete "/invites/{target}";
    FetchEmoji = Get "/custom/emoji/{emoji_id}";
    CreateEmoji = Put "/custom/emoji/{emoji_id}";
    DeleteEmoji = Delete "/custom/emoji/{emoji_id}";
    EditEmoji = Patch "/custom/emoji/{emoji_id}";
    ReportContent = Post "/safety/report";
    FetchAccount = Get "/auth/account/";
    ChangePassword = Patch "/auth/account/change/password";
    ChangeEmail = Patch "/auth/account/change/email";
    Login = Post "/auth/session/login";
    Logout = Post "/auth/session/logout";
    FetchSessions = Get "/auth/session/all";
    RevokeAllSessions = Delete "/auth/session/all";
    RevokeSession = Delete "/auth/session/{id}";
    RenameSession = Patch "/auth/session/{id}";
    CreateMfaTicket = Put "/auth/mfa/ticket";
    FetchMfaStatus = Get "/auth/mfa/";
    FetchRecoveryCodes = Post "/auth/mfa/recovery";
    RegenerateRecoveryCodes = Patch "/auth/mfa/recovery";
    FetchMfaMethods = Get "/auth/mfa/methods";
    EnableTotp = Put "/auth/mfa/totp";
    GenerateTotpSecret = Post "/auth/mfa/totp";
    DisableTotp = Delete "/auth/mfa/totp";
    NeedsOnboarding = Get "/onboard/hello";
    AcknowledgePolicy = Post "/policy/acknowledge";
    FetchSettings = Post "/sync/settings/fetch";
    SetSettings = Post "/sync/settings/set";
    FetchUnreads = Get "/sync/unreads";
    FetchWebhook = Get "/webhooks/{webhook_id}";
    DeleteWebhook = Delete "/webhooks/{webhook_id}";
    EditWebhook = Patch "/webhooks/{webhook_id}";
}

/// Characters that stay as they are in a path segment (RFC 3986, unreserved).
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

impl Route {
    /// `true` when the call changes something on Stoat. Such a call needs a `HumanAction`.
    pub fn is_write(self) -> bool {
        match self {
            // GET, but the server creates the channel when it does not exist.
            Self::OpenDm => true,
            // POST, but these calls only read.
            Self::SearchMessages | Self::FetchSettings | Self::FetchRecoveryCodes => false,
            _ => self.method() != Method::Get,
        }
    }

    /// Fills the template. Each value becomes exactly one path segment.
    pub(crate) fn path(self, params: &[&str]) -> Result<String> {
        let mut params = params.iter();
        let mut path = String::new();
        for segment in self.template().split('/').skip(1) {
            path.push('/');
            if segment.starts_with('{') {
                let value = params
                    .next()
                    .ok_or(Error::InvalidRequest("missing path parameter"))?;
                if value.is_empty() || *value == "." || *value == ".." {
                    return Err(Error::InvalidRequest("path parameter"));
                }
                path.extend(utf8_percent_encode(value, SEGMENT));
            } else {
                path.push_str(segment);
            }
        }
        if params.next().is_some() {
            return Err(Error::InvalidRequest("extra path parameter"));
        }
        Ok(path)
    }

    /// Name of the rate limit bucket, by the rules of the server (`delta/src/util/ratelimits.rs`).
    pub(crate) fn bucket(self, params: &[&str]) -> String {
        let mut template = self.template().split('/').skip(1);
        let (first, second, third) = (
            template.next().unwrap_or(""),
            template.next(),
            template.next(),
        );
        let target = match second {
            Some(second) if second.starts_with('{') => params.first().copied().unwrap_or(""),
            Some(second) => second,
            None => "",
        };
        match (first, third, self.method()) {
            ("users", _, Method::Patch) => format!("users/patch/{target}"),
            ("users", Some("default_avatar"), _) => format!("users/avatar/{target}"),
            ("users", ..) => "users".into(),
            ("channels", Some("messages"), Method::Post) => format!("channels/{target}/post"),
            ("channels", ..) => format!("channels/{target}"),
            ("servers", Some("members"), Method::Delete | Method::Patch)
            | ("servers", Some("bans"), _) => {
                format!("servers/{target}/mod")
            }
            ("servers", ..) => format!("servers/{target}"),
            ("auth", _, Method::Delete) => "auth/delete".into(),
            ("auth", ..) => "auth".into(),
            ("safety", ..) => "safety/report".into(),
            _ => "fallback".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    const OPENAPI: &str = include_str!("../../../docs/vendor/stoat/openapi.json");
    const COVERAGE: &str = include_str!("../../../docs/API_COVERAGE.md");

    fn name(route: &Route) -> String {
        format!("{} {}", route.method().as_str(), route.template())
    }

    #[test]
    fn endpoints_match_spec() {
        let spec: serde_json::Value = serde_json::from_str(OPENAPI).unwrap();
        let documented: BTreeSet<String> = spec["paths"]
            .as_object()
            .unwrap()
            .iter()
            .flat_map(|(path, methods)| {
                methods
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(move |method| format!("{} {path}", method.to_uppercase()))
            })
            .collect();
        // Row: | `METHOD /path` | function or reason | client | state | ...
        let matrix: BTreeMap<String, bool> = COVERAGE
            .lines()
            .filter_map(|line| {
                let cells: Vec<&str> = line.split('|').map(str::trim).collect();
                let endpoint = cells.get(1)?.strip_prefix('`')?.strip_suffix('`')?;
                assert!(
                    matches!(cells[4], "fait" | "hors périmètre"),
                    "no state: {line}"
                );
                Some((endpoint.to_owned(), cells[4] == "fait"))
            })
            .collect();
        assert_eq!(
            matrix.keys().cloned().collect::<BTreeSet<_>>(),
            documented,
            "matrix and specification"
        );

        let client: BTreeSet<String> = Route::ALL.iter().map(name).collect();
        let covered: BTreeSet<String> = matrix
            .into_iter()
            .filter(|(_, done)| *done)
            .map(|(name, _)| name)
            .collect();
        assert_eq!(client, covered, "client and matrix");
    }

    #[test]
    fn a_parameter_cannot_leave_its_segment() {
        assert_eq!(
            Route::AddReaction.path(&["C", "M", "👍/x?y#z"]).unwrap(),
            "/channels/C/messages/M/reactions/%F0%9F%91%8D%2Fx%3Fy%23z"
        );
        assert!(Route::FetchUser.path(&[".."]).is_err());
        assert!(Route::FetchUser.path(&[""]).is_err());
        assert!(Route::FetchUser.path(&[]).is_err());
        assert!(Route::FetchSelf.path(&["x"]).is_err());
        assert_eq!(Route::FetchMfaStatus.path(&[]).unwrap(), "/auth/mfa/");
    }

    #[test]
    fn buckets_follow_the_server() {
        assert_eq!(Route::SendMessage.bucket(&["C"]), "channels/C/post");
        assert_eq!(Route::FetchMessages.bucket(&["C"]), "channels/C");
        assert_eq!(Route::PinMessage.bucket(&["C", "M"]), "channels/C/post");
        assert_eq!(Route::EditMember.bucket(&["S", "U"]), "servers/S/mod");
        assert_eq!(Route::FetchDms.bucket(&[]), "users");
        assert_eq!(Route::RevokeSession.bucket(&["X"]), "auth/delete");
        assert_eq!(Route::CreateServer.bucket(&[]), "servers/create");
    }
}
