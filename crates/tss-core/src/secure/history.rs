use tss_crypto::wire::Attachment;

use super::*;

/// Deliveries that the outbox finished and that the conversations do not know yet.
const DELIVERED: Space = Space::new("sealed_delivered");

/// A line of the history, with its edits and its reactions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub author: Id,
    /// A reply, an edit and a reaction name this ID.
    pub id: LogicalId,
    /// `None` while the message is in the outbox.
    pub stoat_id: Option<Id>,
    pub sent_ms: u64,
    pub timer_s: u32,
    pub reply_to: Option<LogicalId>,
    pub edited: bool,
    pub body: LineBody,
    pub attachments: Vec<Attachment>,
    /// Who used each emoji.
    pub reactions: BTreeMap<String, BTreeSet<Id>>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum LineBody {
    Text(String),
    /// The author changed the timer. 0 stops it.
    TimerChange(u32),
    /// The author asks to end the encryption, or confirms it.
    EndEncryption {
        confirm: bool,
    },
}

/// Never shows the text (I7).
impl std::fmt::Debug for LineBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "Text(hidden)",
            Self::TimerChange(_) => "TimerChange",
            Self::EndEncryption { .. } => "EndEncryption",
        })
    }
}

/// The part of a channel that is encrypted, in Stoat message IDs. A clear message
/// between the two is suspect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Period {
    pub start: Id,
    /// `None` if the conversation is still encrypted.
    pub end: Option<Id>,
}

impl SecureMessage {
    pub fn author(&self) -> Result<Id> {
        local_id(&self.content.sender.user)
    }

    /// The line that this message changes: its own, or the one that it edits or
    /// reacts to.
    pub fn line(&self) -> LogicalId {
        match &self.content.body {
            Body::Edit { target, .. }
            | Body::Reaction { target, .. }
            | Body::ReactionRemoval { target, .. } => *target,
            _ => self.content.logical_id,
        }
    }
}

/// Applies edits and reactions. `messages` are in the order of
/// [`Secure::messages`]. An edit counts only if it has the author of its target.
pub fn lines(messages: &[SecureMessage]) -> Result<Vec<Line>> {
    let mut lines: Vec<Line> = Vec::new();
    let mut places: BTreeMap<LogicalId, Vec<usize>> = BTreeMap::new();
    let mut changes = Vec::new();
    for message in messages {
        let content = &message.content;
        let body = match &content.body {
            Body::Text(text) => LineBody::Text(text.clone()),
            Body::TimerChange(timer) => LineBody::TimerChange(*timer),
            Body::EndEncryption { confirm } => LineBody::EndEncryption { confirm: *confirm },
            Body::Edit { .. } | Body::Reaction { .. } | Body::ReactionRemoval { .. } => {
                changes.push(message);
                continue;
            }
            Body::GroupKey(_) | Body::Acceptance { .. } => continue,
        };
        places
            .entry(content.logical_id)
            .or_default()
            .push(lines.len());
        lines.push(Line {
            author: message.author()?,
            id: content.logical_id,
            stoat_id: message.stoat_id.clone(),
            sent_ms: content.sent_ms,
            timer_s: content.timer_s,
            reply_to: content.reply_to,
            edited: false,
            body,
            attachments: content.attachments.clone(),
            reactions: BTreeMap::new(),
        });
    }
    // A change can come before its target, when the server mixes the order. Edits
    // are first, because one can take the place of a missing target.
    // The server can also mix the edits, so the time of their author decides.
    changes.sort_by_key(|message| match message.content.body {
        Body::Edit { .. } => (false, message.content.sent_ms),
        _ => (true, 0),
    });
    for message in changes {
        let author = message.author()?;
        let known = places.entry(message.line()).or_default();
        if let Body::Edit { target, text } = &message.content.body
            && !known.iter().any(|place| lines[*place].author == author)
        {
            // The edit replaced its target on Stoat before we could read it. It is
            // complete, so it takes the place of the message.
            known.push(lines.len());
            lines.push(Line {
                author,
                id: *target,
                stoat_id: message.stoat_id.clone(),
                sent_ms: message.content.sent_ms,
                timer_s: message.content.timer_s,
                reply_to: message.content.reply_to,
                edited: true,
                body: LineBody::Text(text.clone()),
                attachments: message.content.attachments.clone(),
                reactions: BTreeMap::new(),
            });
            continue;
        }
        let Some(first) = known.first().copied() else {
            continue;
        };
        match &message.content.body {
            Body::Edit { text, .. } => {
                // Another member can copy a logical ID, so look for the author.
                let target = known.iter().find(|place| lines[**place].author == author);
                let Some(line) = target.map(|place| &mut lines[*place]) else {
                    continue;
                };
                if matches!(line.body, LineBody::Text(_)) {
                    line.body = LineBody::Text(text.clone());
                    line.attachments.clone_from(&message.content.attachments);
                    line.reply_to = message.content.reply_to;
                    line.edited = true;
                }
            }
            Body::Reaction { emoji, .. } => {
                let users = lines[first].reactions.entry(emoji.clone()).or_default();
                users.insert(author);
            }
            Body::ReactionRemoval { emoji, .. } => {
                let reactions = &mut lines[first].reactions;
                if let Some(users) = reactions.get_mut(emoji) {
                    users.remove(&author);
                    if users.is_empty() {
                        reactions.remove(emoji);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(lines)
}

/// Notes that Stoat has a sealed item. Give it to [`outbox::deliver`] as `finish`,
/// then call [`Secure::apply_deliveries`].
pub fn note_delivery(nonce: &Nonce, message: &Id, batch: &mut Batch) {
    let (nonce, message) = (nonce.as_str(), message.as_str());
    batch.put(DELIVERED, nonce.as_bytes(), message.as_bytes());
}

impl Secure {
    /// Tells the conversations what [`note_delivery`] noted. Call it after each
    /// delivery, and at the start.
    pub fn apply_deliveries(&mut self, now: u64) -> Result<()> {
        let entries = self.database.run(|db| Ok(db.scan(DELIVERED)?))?;
        for entry in entries {
            let entry = entry?;
            let nonce = String::from_utf8_lossy(&entry.key).into_owned();
            let nonce: Nonce =
                serde_json::from_value(nonce.into()).map_err(|_| SecureError::Damaged)?;
            self.delivered(&nonce, &id_of(&entry.value)?, now)?;
            self.commit(|batch| {
                batch.delete(DELIVERED, &entry.key);
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The decrypted messages of a channel, in the order of Stoat. The ones that wait
    /// in the outbox are last. Edits and reactions are separate: see [`lines`].
    pub fn messages(&self, channel: &Id) -> Result<Vec<SecureMessage>> {
        let entries = self.group_of(MESSAGES, channel)?;
        let mut messages = Vec::with_capacity(entries.len());
        for entry in entries {
            messages.push(open_message(&from_json(&entry?.value)?)?);
        }
        sort(&mut messages);
        Ok(messages)
    }

    /// The decrypted messages of all the channels, for the local search.
    pub fn all_messages(&self) -> Result<BTreeMap<Id, Vec<SecureMessage>>> {
        let entries = self.database.run(|db| Ok(db.scan(MESSAGES)?))?;
        let mut channels: BTreeMap<Id, Vec<SecureMessage>> = BTreeMap::new();
        for entry in entries {
            let message = open_message(&from_json(&entry?.value)?)?;
            let channel = local_id(&message.content.channel)?;
            channels.entry(channel).or_default().push(message);
        }
        channels.values_mut().for_each(|messages| sort(messages));
        Ok(channels)
    }

    /// One line, with all its changes.
    pub fn line(&self, channel: &Id, id: LogicalId) -> Result<Vec<Line>> {
        let mut messages = self.messages(channel)?;
        messages.retain(|message| message.line() == id);
        lines(&messages)
    }

    /// Deletes a line and its changes from this device, for example when its timer
    /// ends. The message keys are already gone, so it cannot come back.
    pub fn forget_line(&mut self, channel: &Id, author: &Id, id: LogicalId) -> Result<()> {
        let mut messages = self.messages(channel)?;
        messages.retain(|message| message.line() == id);
        let mut keys = Vec::new();
        for message in parts(&messages, author) {
            let author = message.author()?;
            keys.push(message_key(channel, &author, message.content.logical_id));
        }
        self.commit(|batch| {
            for key in &keys {
                batch.delete(MESSAGES, key);
            }
            Ok(())
        })
    }

    /// The encrypted parts of a channel, oldest first.
    pub fn periods(&self, channel: &Id) -> Result<Vec<Period>> {
        Ok(self
            .load(channel)?
            .map(|stored| stored.periods)
            .unwrap_or_default())
    }
}

/// The messages that go away with the line of `author`, among all the ones about a
/// logical ID. Another person can copy this ID: their line, their edits and its
/// reactions stay (I6).
pub(crate) fn parts<'a>(
    messages: &'a [SecureMessage],
    author: &'a Id,
) -> impl Iterator<Item = &'a SecureMessage> {
    let theirs = |message: &SecureMessage| {
        let is_change = matches!(
            message.content.body,
            Body::Reaction { .. } | Body::ReactionRemoval { .. }
        );
        (!is_change).then(|| message.content.sender.user.as_str() == author.as_str())
    };
    let alone = messages
        .iter()
        .all(|message| theirs(message) != Some(false));
    messages
        .iter()
        .filter(move |message| theirs(message).unwrap_or(alone))
}

pub(crate) fn sort(messages: &mut [SecureMessage]) {
    messages.sort_by(|a, b| {
        let waiting = |m: &SecureMessage| (m.stoat_id.is_none(), m.content.sent_ms);
        match (&a.stoat_id, &b.stoat_id) {
            // An edit can have the Stoat ID of the message that it replaces.
            (Some(id), Some(other)) => id.cmp(other).then(waiting(a).cmp(&waiting(b))),
            _ => waiting(a).cmp(&waiting(b)),
        }
    });
}
