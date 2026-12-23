use crate::notifications::{NotificationRule, NotificationTarget};
use crate::{id::*, secret::SecretInput, view::*};
use serde::{Deserialize, Serialize};

/// A field of an edition. JSON cannot tell `Some(None)` from `None`, so the
/// three cases have a name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change<T> {
    #[default]
    Keep,
    Clear,
    Set(T),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FriendAction {
    /// Sends a request, or accepts one that was received.
    Add,
    /// Removes a friend, refuses a request or cancels a sent request.
    Remove,
    Block,
    Unblock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageAnchor {
    Latest,
    Before(MessageId),
    After(MessageId),
    Around(MessageId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionTarget {
    ServerDefault(ServerId),
    ServerRole(ServerId, RoleId),
    ChannelDefault(ChannelId),
    ChannelRole(ChannelId, RoleId),
}

/// Shows Stoat that the user is the owner of the account.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountProof {
    pub method: MfaMethod,
    pub code: SecretInput,
}

/// An order of the user. One click makes one command (I9): the page must not
/// send a command that writes to Stoat without a user action.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    // Vault and program.
    Status,
    CreateVault {
        passphrase: SecretInput,
    },
    Unlock {
        passphrase: SecretInput,
    },
    Lock,
    /// The user is active. It only delays the automatic lock.
    Activity,
    GeneratePassphrase,
    EstimatePassphrase {
        passphrase: SecretInput,
    },
    ChangePassphrase {
        current: SecretInput,
        new: SecretInput,
    },
    GetSettings,
    SetSettings(Settings),
    GetProxy,
    /// With a connected account, a change locks the vault: the next unlock uses the new route,
    /// and nothing of the old connection remains.
    SetProxy(Proxy),

    // Stoat account.
    Login {
        instance: String,
        email: String,
        password: SecretInput,
    },
    LoginMfa {
        ticket: MfaTicketRef,
        method: MfaMethod,
        code: SecretInput,
    },
    ImportToken {
        instance: String,
        token: SecretInput,
    },
    Logout,
    /// What Stoat says about the account itself.
    GetAccount,
    /// Stoat always asks for the password here, never for a code.
    ChangeUsername {
        username: String,
        password: SecretInput,
    },
    /// Stoat can wait until the user opens a link sent to the new address.
    ChangeEmail {
        email: String,
        password: SecretInput,
        /// Needed when the second factor is active.
        proof: Option<AccountProof>,
    },
    /// Password of the Stoat account, not the passphrase of the vault.
    ChangePassword {
        current: SecretInput,
        new: SecretInput,
        proof: Option<AccountProof>,
    },
    /// Prepares the second factor. It is active only after [`Self::ConfirmTotp`].
    BeginTotp {
        proof: AccountProof,
    },
    ConfirmTotp {
        code: SecretInput,
    },
    DisableTotp {
        proof: AccountProof,
    },
    ShowRecoveryCodes {
        proof: AccountProof,
    },
    /// The codes of before stop working.
    RenewRecoveryCodes {
        proof: AccountProof,
    },
    ListAccountSessions,
    /// The proofs that Stoat accepts for this account.
    ListMfaMethods,
    /// New terms of the instance that the user did not accept yet.
    ListPolicyChanges,
    AcceptPolicyChanges,
    /// Stoat asks for a proof: the password, or a code if the account uses the
    /// verification in two steps.
    RevokeAccountSession {
        session: AccountSessionId,
        method: MfaMethod,
        code: SecretInput,
    },
    RevokeOtherAccountSessions {
        method: MfaMethod,
        code: SecretInput,
    },
    Snapshot,

    // Messages.
    FetchMessages {
        channel: ChannelId,
        anchor: PageAnchor,
    },
    SendMessage {
        request: RequestId,
        channel: ChannelId,
        content: String,
        replies: Vec<MessageId>,
        mention_replied: bool,
        uploads: Vec<UploadId>,
        /// The state that the user saw. The program refuses to send if the
        /// real state is different (I3, I4).
        expected_privacy: Privacy,
    },
    /// Sends the same bytes again. It never encrypts again (I8). The program
    /// refuses a clear message if the conversation is encrypted now (I3).
    RetryMessage {
        message: MessageId,
        expected_privacy: Privacy,
    },
    /// Cancels a message that is not sent yet.
    DiscardMessage {
        message: MessageId,
    },
    EditMessage {
        message: MessageId,
        content: String,
        expected_privacy: Privacy,
    },
    DeleteMessage {
        message: MessageId,
    },
    SetReaction {
        message: MessageId,
        emoji: ReactionEmoji,
        on: bool,
        expected_privacy: Privacy,
    },
    /// Deletes from 1 to 100 messages of one channel, for the moderators. Stoat
    /// refuses a message older than 7 days.
    DeleteMessages {
        messages: Vec<MessageId>,
    },
    /// Removes all the reactions, for the moderators.
    ClearReactions {
        message: MessageId,
    },
    SetPinned {
        message: MessageId,
        pinned: bool,
    },
    FetchPinned {
        channel: ChannelId,
    },
    /// Search in the local index. It covers all channels if `channel` is absent.
    SearchLocal {
        channel: Option<ChannelId>,
        query: String,
    },
    /// Search by the instance. Refused in an encrypted conversation.
    SearchInstance {
        channel: ChannelId,
        query: String,
    },
    MarkRead {
        channel: ChannelId,
    },
    MarkServerRead {
        server: ServerId,
    },
    Typing {
        channel: ChannelId,
        active: bool,
    },
    DiscardUpload {
        upload: UploadId,
    },

    // People.
    AddFriendByName {
        username: String,
    },
    Friend {
        user: UserId,
        action: FriendAction,
    },
    OpenDirect {
        user: UserId,
    },
    FetchProfile {
        user: UserId,
    },
    EditProfile {
        display_name: Change<String>,
        bio: Change<String>,
        status_text: Change<String>,
        presence: Option<Presence>,
        avatar: Change<UploadId>,
    },

    // Groups and channels.
    CreateGroup {
        name: String,
        members: Vec<UserId>,
    },
    AddGroupMember {
        channel: ChannelId,
        user: UserId,
    },
    RemoveGroupMember {
        channel: ChannelId,
        user: UserId,
    },
    /// Closes a direct conversation, leaves a group or deletes a channel.
    CloseChannel {
        channel: ChannelId,
    },
    EditChannel {
        channel: ChannelId,
        name: Option<String>,
        description: Change<String>,
        icon: Change<UploadId>,
        nsfw: Option<bool>,
    },

    // Servers.
    CreateServer {
        name: String,
    },
    EditServer {
        server: ServerId,
        name: Option<String>,
        description: Change<String>,
        icon: Change<UploadId>,
        categories: Option<Vec<CategoryView>>,
    },
    /// Leaves the server, or deletes it if the user owns it.
    LeaveServer {
        server: ServerId,
    },
    CreateServerChannel {
        server: ServerId,
        name: String,
    },
    FetchMembers {
        server: ServerId,
    },
    EditMember {
        server: ServerId,
        user: UserId,
        nickname: Change<String>,
        roles: Option<Vec<RoleId>>,
        timeout_until: Change<TimestampMs>,
    },
    KickMember {
        server: ServerId,
        user: UserId,
    },
    BanMember {
        server: ServerId,
        user: UserId,
        reason: Option<String>,
    },
    UnbanMember {
        server: ServerId,
        user: UserId,
    },
    ListBans {
        server: ServerId,
    },
    CreateRole {
        server: ServerId,
        name: String,
    },
    EditRole {
        server: ServerId,
        role: RoleId,
        name: Option<String>,
        colour: Change<String>,
        hoist: Option<bool>,
    },
    DeleteRole {
        server: ServerId,
        role: RoleId,
    },
    /// Highest role first. The list has every role of the server.
    OrderRoles {
        server: ServerId,
        roles: Vec<RoleId>,
    },
    SetPermissions {
        target: PermissionTarget,
        value: PermissionOverride,
    },
    /// Newest entries first. `before` is the last entry that the page has.
    FetchAuditLog {
        server: ServerId,
        before: Option<AuditEntryId>,
    },
    /// An emoji of a server that the user is not in.
    FetchEmoji {
        emoji: EmojiId,
    },
    /// The name has 1 to 32 characters: `a-z`, `0-9` and `_`.
    CreateEmoji {
        server: ServerId,
        name: String,
        image: UploadId,
    },
    RenameEmoji {
        emoji: EmojiId,
        name: String,
    },
    DeleteEmoji {
        emoji: EmojiId,
    },
    CreateInvite {
        channel: ChannelId,
    },
    ListInvites {
        server: ServerId,
    },
    DeleteInvite {
        code: InviteCode,
    },
    PreviewInvite {
        code: InviteCode,
    },
    JoinInvite {
        code: InviteCode,
    },

    /// The rules are on Stoat: the instance can read them.
    SetNotificationRule {
        target: NotificationTarget,
        rule: NotificationRule,
    },

    // Reports.
    PrepareReport {
        message: MessageId,
    },
    /// Answers `Conflict` if the message changed after this preview.
    SubmitReport {
        message: MessageId,
        preview: PreviewRef,
        reason: String,
        comment: String,
    },

    // Encryption.
    OfferEncryption {
        channel: ChannelId,
    },
    AcceptOffer {
        channel: ChannelId,
    },
    /// Refuses the offer of the other person.
    DeclineOffer {
        channel: ChannelId,
    },
    /// Takes back the offer of the user.
    CancelOffer {
        channel: ChannelId,
    },
    RenewSession {
        channel: ChannelId,
    },
    /// Sends clear text although other devices of the user seem to use encryption.
    AllowClear {
        channel: ChannelId,
    },
    GetSafetyNumber {
        user: UserId,
    },
    /// Answers `Conflict` if `key` is not the current key of the user.
    SetVerified {
        user: UserId,
        key: KeyRef,
        verified: bool,
    },
    /// Answers `Conflict` if `key` is not the current key of the user.
    CompareQr {
        user: UserId,
        key: KeyRef,
        image: UploadId,
    },
    /// Accepts the new key without marking it as verified. Answers `Conflict`
    /// if the key changed again.
    ConfirmKeyChange {
        channel: ChannelId,
        user: UserId,
        key: KeyRef,
    },
    /// Refuses the new key: the old one stays. Answers `Conflict` if the key
    /// changed again.
    RefuseKeyChange {
        channel: ChannelId,
        user: UserId,
        key: KeyRef,
    },
    /// Answers `Conflict` if the list changed again.
    ConfirmMembers {
        channel: ChannelId,
        list: MembersRef,
    },
    /// Asks for the end of encryption, or confirms the request of the other.
    EndEncryption {
        channel: ChannelId,
    },
    SetTimer {
        channel: ChannelId,
        seconds: Option<u32>,
    },

    // Devices and backups.
    ListDevices,
    /// On the new device. Answers the text to carry to the old one.
    BeginDeviceLink,
    /// On the old device. Answers [`Reply::LinkPackage`].
    CreateLinkPackage {
        recipient: String,
    },
    /// On the new device. Changes nothing, answers [`Reply::LinkFingerprint`].
    InspectLinkPackage {
        package: UploadId,
    },
    /// On the new device, after the user compared the fingerprints. Answers
    /// `Conflict` if the package has another one.
    FinishDeviceLink {
        package: UploadId,
        fingerprint: String,
    },
    RevokeDevice {
        device: DeviceId,
        /// Somebody else can have its keys: the account gets new ones, and the
        /// contacts see a key change.
        stolen: bool,
    },
    ExportBackup {
        passphrase: SecretInput,
    },
    InspectBackup {
        file: UploadId,
        passphrase: SecretInput,
    },
    ImportBackup {
        file: UploadId,
        passphrase: SecretInput,
        /// The devices of the backup still exist. If not, they are removed.
        keep_devices: bool,
    },
}

impl Command {
    /// Commands that work while the vault is locked. The server refuses all
    /// the others before they reach the program.
    pub const fn allowed_while_locked(&self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::CreateVault { .. }
                | Self::Unlock { .. }
                | Self::Lock
                | Self::GeneratePassphrase
                | Self::EstimatePassphrase { .. }
        )
    }
}

/// The answer to a [`Command`]. Commands that only change something answer
/// [`Reply::Done`], and the new state arrives as an event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    Status(AppStatus),
    Settings(Settings),
    Proxy(Proxy),
    Passphrase(SecretInput),
    Strength(PassphraseStrength),
    Login(LoginOutcome),
    Account(AccountView),
    TotpSetup(TotpSetup),
    RecoveryCodes(Vec<SecretInput>),
    AccountSessions(Vec<AccountSessionView>),
    MfaMethods(Vec<MfaMethod>),
    PolicyChanges(Vec<PolicyChangeView>),
    Snapshot(Box<Snapshot>),
    Messages(MessagePage),
    /// The message is in the outbox. Its progress arrives as events.
    Queued(Box<MessageView>),
    Channel(Box<ChannelView>),
    Server(Box<ServerView>),
    Profile(Box<ProfileView>),
    Members(MemberPage),
    Bans(Vec<BanView>),
    Role(RoleView),
    AuditLog(AuditLogPage),
    Emoji(EmojiView),
    Invite(InviteView),
    Invites(Vec<InviteView>),
    Report(ReportPreview),
    SafetyNumber(SafetyNumberView),
    QrComparison(QrComparison),
    Devices(Vec<DeviceView>),
    LinkRecipient(String),
    /// The file for the new device, and the 30 digits that both devices show.
    LinkPackage {
        media: MediaRef,
        name: String,
        fingerprint: String,
    },
    LinkFingerprint(String),
    /// A file to download through the media route.
    File {
        media: MediaRef,
        name: String,
    },
    Backup(BackupSummary),
}
