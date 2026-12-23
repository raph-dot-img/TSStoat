//! What the interface shows. Display names, texts and topics come from Stoat
//! or from a contact: they are hostile text, never markup.
use crate::id::*;
use crate::notifications::NotificationRules;
use crate::secret::SecretInput;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Milliseconds since the Unix epoch.
pub type TimestampMs = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// First launch: there is no vault in this profile.
    NoVault,
    Locked,
    /// The vault is open, and no Stoat account is connected.
    LoggedOut,
    Ready,
}

/// Functions that the program has now. The interface hides the others, so that
/// no button is without effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    DirectEncryption,
    GroupEncryption,
    EncryptedFiles,
    Devices,
    Backups,
    DisappearingMessages,
    Reports,
    Notifications,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStatus {
    pub phase: Phase,
    pub profile: String,
    pub version: String,
    pub default_instance: String,
    pub features: BTreeSet<Feature>,
    /// Remaining wait before a new passphrase try.
    pub unlock_wait_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    Fr,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub locale: Locale,
    pub theme: Theme,
    /// Translucent bars and windows. Settings saved before 0.2 do not have it.
    #[serde(default = "enabled")]
    pub glass: bool,
    pub auto_lock_minutes: u32,
    pub notifications: bool,
    /// Off by default: a notification then says only that a message arrived.
    pub notification_content: bool,
    pub typing_in_clear: bool,
    /// Off by default (SPEC section 10).
    pub typing_in_encrypted: bool,
    pub send_read_receipts: bool,
}

const fn enabled() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locale: Locale::Fr,
            theme: Theme::System,
            glass: true,
            auto_lock_minutes: 15,
            notifications: false,
            notification_content: false,
            typing_in_clear: true,
            typing_in_encrypted: false,
            send_read_receipts: true,
        }
    }
}

/// Route of the traffic to Stoat. It is not in [`Settings`]: a backup or a late page must never
/// put the program back on a direct connection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Proxy {
    #[default]
    Direct,
    /// `address` is an IP address and a port.
    Tor { address: String },
    /// Another SOCKS5 proxy, without authentication.
    Socks5 { address: String },
}

impl Proxy {
    /// Address of the Tor service. Tor Browser uses the port 9150.
    pub const TOR: &'static str = "127.0.0.1:9050";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassphraseStrength {
    /// Estimated logarithm in base 2 of the number of tries.
    pub bits: u32,
    pub acceptable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Connecting,
    Online,
    /// Waiting before a new try.
    Offline {
        retry_in_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Online,
    Idle,
    Focus,
    Busy,
    Invisible,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relationship {
    None,
    Me,
    Friend,
    Outgoing,
    Incoming,
    Blocked,
    BlockedByOther,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserView {
    pub id: UserId,
    pub username: String,
    pub discriminator: String,
    pub display_name: Option<String>,
    pub avatar: Option<MediaRef>,
    pub presence: Presence,
    pub status_text: Option<String>,
    pub relationship: Relationship,
    pub bot: bool,
}

impl UserView {
    pub fn shown_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.username)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileView {
    pub user: UserView,
    pub bio: Option<String>,
    pub background: Option<MediaRef>,
    pub mutual_friends: Vec<UserId>,
    pub mutual_servers: Vec<ServerId>,
    pub trust: Option<Trust>,
}

/// What the user may do. The program computes it from Stoat permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Abilities {
    pub send: bool,
    pub attach: bool,
    pub react: bool,
    pub manage_messages: bool,
    pub manage_channel: bool,
    pub manage_server: bool,
    pub manage_roles: bool,
    pub manage_permissions: bool,
    pub kick: bool,
    pub ban: bool,
    pub timeout: bool,
    pub assign_roles: bool,
    pub manage_nicknames: bool,
    pub change_own_nickname: bool,
    pub invite: bool,
    pub manage_emojis: bool,
    pub view_audit_log: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    SavedNotes,
    Direct,
    Group,
    ServerText,
    /// Shown, but calls are out of scope of version 1.
    ServerVoice,
}

/// States of SPEC section 7.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EncryptionState {
    Plain,
    OfferSent,
    OfferReceived,
    Encrypted,
    KeyChanged,
    NeedsRekey,
}

impl EncryptionState {
    /// Privacy of the next message, if one can be sent.
    pub const fn next_message(self) -> Privacy {
        match self {
            Self::Plain | Self::OfferSent | Self::OfferReceived => Privacy::Clear,
            Self::Encrypted | Self::KeyChanged | Self::NeedsRekey => Privacy::Encrypted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Privacy {
    Clear,
    Encrypted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    Unverified,
    Verified,
    KeyChanged,
}

/// The permanent badge of SPEC section 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Badge {
    EncryptedVerified,
    EncryptedUnverified,
    Clear,
}

impl Badge {
    pub const fn of(state: EncryptionState, trust: Trust) -> Self {
        match (state, trust) {
            (EncryptionState::Encrypted | EncryptionState::NeedsRekey, Trust::Verified) => {
                Self::EncryptedVerified
            }
            (
                EncryptionState::Encrypted
                | EncryptionState::NeedsRekey
                | EncryptionState::KeyChanged,
                _,
            ) => Self::EncryptedUnverified,
            _ => Self::Clear,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChange {
    pub user: UserId,
    /// The new key, not accepted yet.
    pub key: KeyRef,
}

/// Why an encrypted conversation refuses to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendBlock {
    KeyChanged {
        changes: Vec<KeyChange>,
    },
    /// Members or devices that the user has not confirmed.
    NewMembers {
        users: Vec<UserId>,
        list: MembersRef,
    },
    NeedsRekey,
    /// Encrypted messages for other devices arrive in this conversation, which is
    /// in clear text here. The user offers encryption, or allows clear text.
    /// The same for a new channel with a person who has an encrypted conversation in
    /// another channel.
    EncryptedElsewhere,
    /// The instance now shows another person, or a group, in this channel. The keys
    /// are for the person of before.
    PersonChanged,
    /// The program cannot read the state of the encryption now.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSecurity {
    pub state: EncryptionState,
    /// In a group: the lowest trust among the members.
    pub trust: Trust,
    pub block: Option<SendBlock>,
    /// Members of a group who have not enabled TSStoat.
    pub missing_members: Vec<UserId>,
    /// Offer of the other person.
    pub offer_expires_at: Option<TimestampMs>,
    /// Offer of the user of this program.
    pub own_offer_expires_at: Option<TimestampMs>,
    /// One side asked, in an encrypted message, to end encryption. It can be
    /// the user of this program.
    pub end_requested_by: Option<UserId>,
    pub timer_seconds: Option<u32>,
    /// The other person offers to renew the session, or adds a device. The user
    /// answers with `AcceptOffer` or `DeclineOffer`.
    pub renewal_offered: bool,
    /// The user did the same, and waits for the answer.
    pub renewal_sent: bool,
    /// A member of the group sees another list of members than this program. The
    /// instance can be the cause.
    pub members_differ: bool,
}

impl ConversationSecurity {
    pub fn badge(&self) -> Badge {
        Badge::of(self.state, self.trust)
    }
}

impl Default for ConversationSecurity {
    fn default() -> Self {
        Self {
            state: EncryptionState::Plain,
            trust: Trust::Unverified,
            block: None,
            missing_members: Vec::new(),
            offer_expires_at: None,
            own_offer_expires_at: None,
            end_requested_by: None,
            timer_seconds: None,
            renewal_offered: false,
            renewal_sent: false,
            members_differ: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelView {
    pub id: ChannelId,
    pub kind: ChannelKind,
    /// Empty for a direct conversation: the interface shows the other person.
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<MediaRef>,
    pub server: Option<ServerId>,
    pub owner: Option<UserId>,
    /// Members of a direct conversation or of a group.
    pub recipients: Vec<UserId>,
    pub last_message_at: Option<TimestampMs>,
    pub unread: bool,
    pub mentions: u32,
    pub nsfw: bool,
    /// Server channels only.
    pub default_permissions: Option<PermissionOverride>,
    pub role_permissions: Vec<RolePermissions>,
    pub abilities: Abilities,
    pub security: ConversationSecurity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryView {
    pub id: CategoryId,
    pub title: String,
    pub channels: Vec<ChannelId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionOverride {
    pub allow: u64,
    pub deny: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolePermissions {
    pub role: RoleId,
    pub permissions: PermissionOverride,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleView {
    pub id: RoleId,
    pub name: String,
    pub colour: Option<String>,
    pub hoist: bool,
    pub rank: i64,
    pub permissions: PermissionOverride,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerView {
    pub id: ServerId,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<MediaRef>,
    pub owner: UserId,
    /// Channels in no category, then the categories, in display order.
    pub channels: Vec<ChannelId>,
    pub categories: Vec<CategoryView>,
    pub roles: Vec<RoleView>,
    pub default_permissions: u64,
    pub abilities: Abilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberView {
    pub user: UserId,
    pub nickname: Option<String>,
    pub avatar: Option<MediaRef>,
    pub roles: Vec<RoleId>,
    pub timeout_until: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmojiView {
    pub id: EmojiId,
    pub name: String,
    pub server: Option<ServerId>,
    pub media: MediaRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// In bytes of UTF-8, not in characters.
    pub message_length: u32,
    pub attachments: u32,
    pub attachment_bytes: u64,
    pub group_members: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub me: UserId,
    pub instance: String,
    pub limits: Limits,
    pub connection: Connection,
    pub users: Vec<UserView>,
    pub servers: Vec<ServerView>,
    pub channels: Vec<ChannelView>,
    pub emojis: Vec<EmojiView>,
    pub notifications: NotificationRules,
}

/// How a message is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protection {
    Clear,
    Encrypted,
    /// Clear message received in an encrypted conversation: red alert.
    ClearInEncrypted,
    Undecryptable(UndecryptableReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndecryptableReason {
    NoSession,
    Damaged,
    /// Another channel, sender or instance than the encrypted content says.
    WrongContext,
    NotForThisDevice,
    UnsupportedVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Sent,
    Queued,
    Sending {
        sent_bytes: u64,
        total_bytes: u64,
    },
    Failed {
        error: crate::ErrorCode,
        can_retry: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// Raster image from the allowed list.
    Image,
    Audio,
    Video,
    /// Offered as a download only.
    File,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentView {
    pub media: MediaRef,
    pub name: String,
    pub size: u64,
    pub kind: MediaKind,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReactionEmoji {
    Unicode(String),
    Custom(EmojiId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionView {
    pub emoji: ReactionEmoji,
    pub users: Vec<UserId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemNotice {
    MemberAdded {
        user: UserId,
        by: Option<UserId>,
    },
    MemberRemoved {
        user: UserId,
        by: Option<UserId>,
    },
    MemberJoined {
        user: UserId,
    },
    MemberLeft {
        user: UserId,
    },
    MemberKicked {
        user: UserId,
    },
    MemberBanned {
        user: UserId,
    },
    ChannelRenamed {
        name: String,
        by: UserId,
    },
    ChannelDescriptionChanged {
        by: UserId,
    },
    ChannelIconChanged {
        by: UserId,
    },
    OwnerChanged {
        from: UserId,
        to: UserId,
    },
    MessagePinned {
        by: UserId,
    },
    MessageUnpinned {
        by: UserId,
    },
    EncryptionOffered {
        by: UserId,
    },
    EncryptionStarted,
    EncryptionEnded,
    KeyChanged {
        user: UserId,
    },
    TimerChanged {
        by: UserId,
        seconds: Option<u32>,
    },
    Text(String),
    /// A notice that this version does not know, or a call.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbedView {
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub site: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageView {
    pub id: MessageId,
    pub channel: ChannelId,
    pub author: UserId,
    /// Name given by a bridge or a webhook. Shown with a mark, never alone.
    pub masquerade_name: Option<String>,
    /// Markdown source.
    pub content: String,
    pub system: Option<SystemNotice>,
    pub created_at: TimestampMs,
    pub edited_at: Option<TimestampMs>,
    pub replies: Vec<MessageId>,
    pub mentions: Vec<UserId>,
    pub attachments: Vec<AttachmentView>,
    /// Always empty in an encrypted conversation.
    pub embeds: Vec<EmbedView>,
    pub reactions: Vec<ReactionView>,
    pub pinned: bool,
    pub protection: Protection,
    pub delivery: Delivery,
    pub expires_at: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePage {
    /// Oldest first.
    pub messages: Vec<MessageView>,
    /// Users and quoted messages that the page may not know yet.
    pub users: Vec<UserView>,
    pub quoted: Vec<MessageView>,
    pub has_older: bool,
    pub has_newer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberPage {
    pub members: Vec<MemberView>,
    pub users: Vec<UserView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    /// Shown as the instance gives it, whole or with a part hidden.
    pub email: String,
    /// The second factor is active.
    pub totp: bool,
    /// The proofs that Stoat accepts now.
    pub methods: Vec<MfaMethod>,
}

/// What the user copies in an authenticator application, and on paper. The page
/// must show it (ADR 0026). The program keeps no copy.
#[derive(Clone, Serialize, Deserialize)]
pub struct TotpSetup {
    pub secret: SecretInput,
    /// The same secret, for the camera of a telephone.
    pub qr: QrMatrix,
    pub recovery_codes: Vec<SecretInput>,
}

impl std::fmt::Debug for TotpSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TotpSetup([redacted])")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSessionView {
    pub id: AccountSessionId,
    pub name: String,
    pub current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MfaMethod {
    Totp,
    Recovery,
    Password,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginOutcome {
    LoggedIn,
    Mfa {
        ticket: MfaTicketRef,
        methods: Vec<MfaMethod>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteView {
    pub code: InviteCode,
    pub server: Option<ServerId>,
    pub server_name: String,
    pub channel_name: String,
    pub member_count: Option<u64>,
    pub inviter_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanView {
    pub user: UserView,
    pub reason: Option<String>,
}

/// Kinds of the audit log, with the names of Stoat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuditKind {
    MessageDelete,
    MessageBulkDelete,
    MessagePin,
    MessageUnpin,
    BanCreate,
    BanDelete,
    ChannelCreate,
    ChannelEdit,
    ChannelRolePermissionsEdit,
    ChannelDelete,
    MemberEdit,
    MemberKick,
    ServerEdit,
    RoleEdit,
    RoleCreate,
    RoleDelete,
    RolesReorder,
    InviteCreate,
    InviteDelete,
    WebhookCreate,
    WebhookDelete,
    EmojiCreate,
    EmojiUpdate,
    EmojiDelete,
    /// A kind that this version does not know.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntryView {
    pub id: AuditEntryId,
    pub at: TimestampMs,
    pub by: UserId,
    pub kind: AuditKind,
    /// The person that the action is about.
    pub target: Option<UserId>,
    pub channel: Option<ChannelId>,
    pub role: Option<RoleId>,
    /// Name of the object at that time.
    pub name: Option<String>,
    /// Number of deleted messages.
    pub count: Option<u64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogPage {
    /// Newest first.
    pub entries: Vec<AuditEntryView>,
    pub users: Vec<UserView>,
    pub has_older: bool,
}

/// New terms of the instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyChangeView {
    pub description: String,
    /// Not checked: open it like any other link of a message.
    pub url: String,
    pub effective_at: TimestampMs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QrMatrix {
    pub width: u32,
    /// Row by row, `width * width` cells. `true` is dark.
    pub cells: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyNumberView {
    pub user: UserId,
    /// Key of the user that these digits cover.
    pub key: KeyRef,
    /// 60 digits.
    pub digits: String,
    pub qr: QrMatrix,
    pub trust: Trust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QrComparison {
    Match,
    Mismatch,
    /// The image has no readable safety number code.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceView {
    pub id: DeviceId,
    pub current: bool,
    pub added_at: TimestampMs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupSignature {
    Valid,
    /// The signature matches the key in the backup, but this installation
    /// does not know the account key yet.
    KeyUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSummary {
    pub account: String,
    pub created_at: TimestampMs,
    pub messages: u64,
    pub signature: BackupSignature,
}

/// What happened to the metadata of an uploaded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileMetadata {
    Removed,
    /// The user asked to keep it.
    Kept,
    /// The program does not know this format. The interface warns before the
    /// message is sent (SPEC section 7.6).
    NotRemoved,
    /// Not an image.
    NotApplicable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadReceipt {
    pub id: UploadId,
    pub metadata: FileMetadata,
}

/// Exactly what a report sends to the instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportPreview {
    pub preview: PreviewRef,
    pub message: MessageId,
    /// Decrypted text that becomes visible to the moderators, if any.
    pub revealed_text: Option<String>,
    pub revealed_files: Vec<String>,
    pub encrypted: bool,
}
