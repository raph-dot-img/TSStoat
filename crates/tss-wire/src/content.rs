use std::fmt;

use prost::Message as _;
use zeroize::{Zeroize as _, Zeroizing};

use crate::account::SignedIdentity;
use crate::codec::{array, bounded, decode};
use crate::envelope::OfferId;
use crate::error::{Result, WireError};
use crate::ids::{AccountId, DeviceId, StoatId};
use crate::limits::{
    MAX_AGE_IDENTITY, MAX_ATTACHMENTS, MAX_CONTENT, MAX_EMOJI, MAX_FILE_NAME, MAX_GROUP_KEY,
    MAX_MEDIA_TYPE, MAX_REMOTE_NAME, MAX_TEXT, MAX_TIMER_S,
};
use crate::padding::{pad, unpad};
use crate::proto::{self, content::Body as ProtoBody};

const VERSION: u32 = 1;

/// Random ID that the author gives to a message. It is unique per author.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalId(pub [u8; 16]);

/// What only the recipients see. `Debug` never shows the body.
#[derive(Clone, PartialEq, Eq)]
pub struct Content {
    pub logical_id: LogicalId,
    pub sender: AccountId,
    pub sender_device: DeviceId,
    pub channel: StoatId,
    pub sent_ms: u64,
    pub reply_to: Option<LogicalId>,
    /// Disappearing timer in seconds. 0 means no timer.
    pub timer_s: u32,
    pub attachments: Vec<Attachment>,
    pub identity_update: Option<SignedIdentity>,
    /// Counter of the sender's current identity document.
    pub identity_counter: u64,
    /// Counter of the recipient's identity document that the sender has. 0 in a
    /// group ciphertext, which has many recipients.
    pub known_counter: u64,
    /// The members as the sender sees them. Only in a group ciphertext.
    pub roster_hash: Option<[u8; 32]>,
    pub body: Body,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Body {
    Text(String),
    Edit {
        target: LogicalId,
        text: String,
    },
    Reaction {
        target: LogicalId,
        emoji: String,
    },
    ReactionRemoval {
        target: LogicalId,
        emoji: String,
    },
    /// A Sender Key.
    GroupKey(Zeroizing<Vec<u8>>),
    TimerChange(u32),
    EndEncryption {
        confirm: bool,
    },
    Acceptance {
        offer_id: OfferId,
        offer_hash: [u8; 32],
    },
}

/// An encrypted file, and all that is necessary to open it.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub remote_name: String,
    pub name: String,
    pub media_type: String,
    pub age_identity: Zeroizing<String>,
    pub ciphertext_sha256: [u8; 32],
    pub ciphertext_size: u64,
    pub plaintext_size: u64,
}

impl Body {
    /// Name of the type, safe for a log.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Edit { .. } => "edit",
            Self::Reaction { .. } => "reaction",
            Self::ReactionRemoval { .. } => "reaction_removal",
            Self::GroupKey(_) => "group_key",
            Self::TimerChange(_) => "timer_change",
            Self::EndEncryption { .. } => "end_encryption",
            Self::Acceptance { .. } => "acceptance",
        }
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind())
    }
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content")
            .field("body", &self.body)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachment").finish_non_exhaustive()
    }
}

impl Drop for proto::Attachment {
    fn drop(&mut self) {
        self.age_identity.zeroize();
    }
}

impl Drop for proto::GroupKey {
    fn drop(&mut self) {
        self.distribution.zeroize();
    }
}

impl Content {
    /// Checks the content with the rules that a receiver applies, encodes it and
    /// pads it.
    pub fn encode_padded(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.check()?;
        let message = self.to_proto();
        let mut bytes = Vec::with_capacity(message.encoded_len());
        message
            .encode(&mut bytes)
            .map_err(|_| WireError::TooLarge("content"))?;
        pad(bytes)
    }

    pub fn decode_padded(padded: &[u8]) -> Result<Self> {
        let bytes = unpad(padded)?;
        let content = Self::from_proto(decode(bytes, MAX_CONTENT, "content")?)?;
        content.check()?;
        Ok(content)
    }

    fn check(&self) -> Result<()> {
        if self.attachments.len() > MAX_ATTACHMENTS {
            return Err(WireError::TooLarge("attachment list"));
        }
        if self.timer_s > MAX_TIMER_S {
            return Err(WireError::TooLarge("timer"));
        }
        self.attachments.iter().try_for_each(Attachment::check)?;
        match &self.body {
            Body::Text(text) | Body::Edit { text, .. } => {
                if text.len() > MAX_TEXT {
                    return Err(WireError::TooLarge("text"));
                }
                if text.is_empty() && self.attachments.is_empty() {
                    return Err(WireError::Missing("text"));
                }
                return Ok(());
            }
            Body::Reaction { emoji, .. } | Body::ReactionRemoval { emoji, .. } => {
                bounded(emoji.len(), MAX_EMOJI, "emoji")?;
            }
            Body::GroupKey(distribution) => {
                bounded(distribution.len(), MAX_GROUP_KEY, "group key")?;
            }
            Body::TimerChange(timer) if *timer > MAX_TIMER_S => {
                return Err(WireError::TooLarge("timer"));
            }
            Body::Acceptance { .. } if self.identity_update.is_none() => {
                return Err(WireError::Missing("identity"));
            }
            Body::TimerChange(_) | Body::EndEncryption { .. } | Body::Acceptance { .. } => {}
        }
        if !self.attachments.is_empty() || self.reply_to.is_some() {
            return Err(WireError::Invalid("reply or attachment"));
        }
        Ok(())
    }

    fn to_proto(&self) -> proto::Content {
        let reaction = |target: &LogicalId, emoji: &String| proto::Reaction {
            target: target.0.to_vec(),
            emoji: emoji.clone(),
        };
        let body = match &self.body {
            Body::Text(body) => ProtoBody::Text(proto::Text { body: body.clone() }),
            Body::Edit { target, text } => ProtoBody::Edit(proto::Edit {
                target: target.0.to_vec(),
                body: text.clone(),
            }),
            Body::Reaction { target, emoji } => ProtoBody::Reaction(reaction(target, emoji)),
            Body::ReactionRemoval { target, emoji } => {
                ProtoBody::ReactionRemoval(reaction(target, emoji))
            }
            Body::GroupKey(distribution) => ProtoBody::GroupKey(proto::GroupKey {
                distribution: distribution.to_vec(),
            }),
            Body::TimerChange(timer_s) => {
                ProtoBody::TimerChange(proto::TimerChange { timer_s: *timer_s })
            }
            Body::EndEncryption { confirm } => {
                ProtoBody::EndEncryption(proto::EndEncryption { confirm: *confirm })
            }
            Body::Acceptance {
                offer_id,
                offer_hash,
            } => ProtoBody::Acceptance(proto::Acceptance {
                offer_id: offer_id.to_vec(),
                offer_hash: offer_hash.to_vec(),
            }),
        };
        proto::Content {
            version: VERSION,
            logical_id: self.logical_id.0.to_vec(),
            instance: self.sender.instance.to_string(),
            channel_id: self.channel.to_string(),
            sender_id: self.sender.user.to_string(),
            sender_device: self.sender_device.into(),
            sent_ms: self.sent_ms,
            reply_to: self.reply_to.map(|id| id.0.to_vec()).unwrap_or_default(),
            timer_s: self.timer_s,
            attachments: self.attachments.iter().map(Attachment::to_proto).collect(),
            identity_update: self.identity_update.as_ref().map(SignedIdentity::to_proto),
            identity_counter: self.identity_counter,
            known_counter: self.known_counter,
            roster_hash: self.roster_hash.map(Vec::from).unwrap_or_default(),
            body: Some(body),
        }
    }

    fn from_proto(value: proto::Content) -> Result<Self> {
        if value.version != VERSION {
            let version = u8::try_from(value.version).unwrap_or(u8::MAX);
            return Err(WireError::UnsupportedVersion(version));
        }
        let logical_id = |bytes: &[u8]| array(bytes, "logical ID").map(LogicalId);
        let body = match value.body.ok_or(WireError::Missing("content body"))? {
            ProtoBody::Text(text) => Body::Text(text.body),
            ProtoBody::Edit(edit) => Body::Edit {
                target: logical_id(&edit.target)?,
                text: edit.body,
            },
            ProtoBody::Reaction(r) => Body::Reaction {
                target: logical_id(&r.target)?,
                emoji: r.emoji,
            },
            ProtoBody::ReactionRemoval(r) => Body::ReactionRemoval {
                target: logical_id(&r.target)?,
                emoji: r.emoji,
            },
            ProtoBody::GroupKey(mut key) => {
                Body::GroupKey(Zeroizing::new(std::mem::take(&mut key.distribution)))
            }
            ProtoBody::TimerChange(timer) => Body::TimerChange(timer.timer_s),
            ProtoBody::EndEncryption(end) => Body::EndEncryption {
                confirm: end.confirm,
            },
            ProtoBody::Acceptance(acceptance) => Body::Acceptance {
                offer_id: array(&acceptance.offer_id, "offer ID")?,
                offer_hash: array(&acceptance.offer_hash, "offer hash")?,
            },
        };
        Ok(Self {
            logical_id: logical_id(&value.logical_id)?,
            sender: AccountId {
                instance: value.instance.parse()?,
                user: value.sender_id.parse()?,
            },
            sender_device: value.sender_device.try_into()?,
            channel: value.channel_id.parse()?,
            sent_ms: value.sent_ms,
            reply_to: match value.reply_to.as_slice() {
                [] => None,
                id => Some(logical_id(id)?),
            },
            timer_s: value.timer_s,
            attachments: value
                .attachments
                .into_iter()
                .map(Attachment::from_proto)
                .collect::<Result<_>>()?,
            identity_update: value
                .identity_update
                .map(SignedIdentity::from_proto)
                .transpose()?,
            identity_counter: value.identity_counter,
            known_counter: value.known_counter,
            roster_hash: match value.roster_hash.as_slice() {
                [] => None,
                hash => Some(array(hash, "roster hash")?),
            },
            body,
        })
    }
}

impl Attachment {
    fn check(&self) -> Result<()> {
        bounded(self.remote_name.len(), MAX_REMOTE_NAME, "remote name")?;
        bounded(self.name.len(), MAX_FILE_NAME, "file name")?;
        bounded(self.media_type.len(), MAX_MEDIA_TYPE, "media type")?;
        bounded(self.age_identity.len(), MAX_AGE_IDENTITY, "file key")?;
        let safe = |c: u8| c.is_ascii_alphanumeric() || c == b'.';
        if !self.remote_name.bytes().all(safe) {
            return Err(WireError::Invalid("remote name"));
        }
        // The real name ends up in a "save as" dialog.
        if matches!(self.name.as_str(), "." | "..")
            || self.name.contains(['/', '\\'])
            || self.name.chars().any(char::is_control)
        {
            return Err(WireError::Invalid("file name"));
        }
        if !self.media_type.bytes().all(|c| c.is_ascii_graphic()) {
            return Err(WireError::Invalid("media type"));
        }
        if self.plaintext_size > self.ciphertext_size {
            return Err(WireError::Invalid("file size"));
        }
        Ok(())
    }

    fn to_proto(&self) -> proto::Attachment {
        proto::Attachment {
            remote_name: self.remote_name.clone(),
            name: self.name.clone(),
            media_type: self.media_type.clone(),
            age_identity: self.age_identity.to_string(),
            ciphertext_sha256: self.ciphertext_sha256.to_vec(),
            ciphertext_size: self.ciphertext_size,
            plaintext_size: self.plaintext_size,
        }
    }

    fn from_proto(mut value: proto::Attachment) -> Result<Self> {
        Ok(Self {
            ciphertext_sha256: array(&value.ciphertext_sha256, "file hash")?,
            remote_name: std::mem::take(&mut value.remote_name),
            name: std::mem::take(&mut value.name),
            media_type: std::mem::take(&mut value.media_type),
            age_identity: Zeroizing::new(std::mem::take(&mut value.age_identity)),
            ciphertext_size: value.ciphertext_size,
            plaintext_size: value.plaintext_size,
        })
    }
}
