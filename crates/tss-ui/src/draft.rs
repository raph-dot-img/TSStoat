//! Text and files that the user prepares, for one conversation.
use tss_ipc::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingFile {
    pub key: u64,
    pub name: String,
    pub size: u64,
    /// Absent during the copy to the program.
    pub receipt: Option<UploadReceipt>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub text: String,
    pub reply: Option<MessageId>,
    pub mention: bool,
    pub editing: Option<MessageId>,
    pub files: Vec<PendingFile>,
    /// Strongest protection that the user saw while writing. Words written for
    /// an encrypted conversation must not leave in clear without a decision.
    privacy: Option<Privacy>,
    /// Kept after a lost answer, so that a second try is not a second message.
    request: Option<RequestId>,
    /// What the user was writing before they edited a message.
    aside: Option<Box<Draft>>,
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Runs an edit of the user, who sees the privacy `seen`.
    pub fn change(&mut self, seen: Privacy, edit: impl FnOnce(&mut Self)) {
        let before = (self.text.clone(), self.files.clone());
        edit(self);
        if (&self.text, &self.files) == (&before.0, &before.1) {
            return;
        }
        self.request = None;
        if self.is_empty() && self.editing.is_none() {
            self.privacy = None;
        } else if seen == Privacy::Encrypted || self.privacy.is_none() {
            self.privacy = Some(seen);
        }
    }

    /// The text was written for an encrypted conversation, which is now clear.
    pub fn needs_consent(&self, seen: Privacy) -> bool {
        seen == Privacy::Clear && self.privacy == Some(Privacy::Encrypted) && !self.is_empty()
    }

    /// The user agrees to send it in clear.
    pub fn consent(&mut self) {
        self.privacy = Some(Privacy::Clear);
    }

    pub fn start_edit(&mut self, message: &MessageView) {
        let before = std::mem::take(self);
        let aside = if before.editing.is_some() {
            before.aside
        } else {
            (!before.is_empty() || before.reply.is_some()).then(|| Box::new(before))
        };
        *self = Self {
            text: message.content.clone(),
            editing: Some(message.id.clone()),
            privacy: Some(if message.protection == Protection::Encrypted {
                Privacy::Encrypted
            } else {
                Privacy::Clear
            }),
            aside,
            ..Self::default()
        };
    }

    /// Stops the edition or the answer. The text written before comes back.
    pub fn stop_context(&mut self) {
        if self.editing.is_some() {
            *self = self.aside.take().map(|d| *d).unwrap_or_default();
        } else {
            self.reply = None;
        }
    }

    /// Takes the draft to send it. What was aside comes back.
    pub fn take(&mut self) -> Self {
        let mut taken = std::mem::take(self);
        if let Some(aside) = taken.aside.take() {
            *self = *aside;
        }
        taken
    }

    /// Identifier of the message, the same one after a lost answer.
    pub fn request(&mut self, new: impl FnOnce() -> Option<RequestId>) -> Option<RequestId> {
        if self.request.is_none() {
            self.request = new();
        }
        self.request.clone()
    }

    /// Puts back a draft that the program did not accept. Nothing that the user
    /// typed since then is lost. `unsure`: the program may have accepted it.
    pub fn give_back(&mut self, mut refused: Self, unsure: bool) {
        if refused.editing.is_some() {
            let now = std::mem::take(self);
            refused.aside = (now != Self::default()).then(|| Box::new(now));
            *self = refused;
        } else if self.editing.is_some() {
            self.aside
                .get_or_insert_default()
                .give_back(refused, unsure);
        } else {
            let alone = self.is_empty();
            if !alone {
                refused.text.push('\n');
                refused.text.push_str(&self.text);
                refused.files.append(&mut self.files);
            }
            if !(alone && unsure) {
                refused.request = None;
            }
            if self.reply.is_some() {
                refused.reply = self.reply.take();
                refused.mention = self.mention;
            }
            if self.privacy == Some(Privacy::Encrypted) {
                refused.privacy = self.privacy;
            }
            *self = refused;
        }
    }

    pub fn file_mut(&mut self, key: u64) -> Option<&mut PendingFile> {
        match self.files.iter().position(|f| f.key == key) {
            Some(index) => self.files.get_mut(index),
            None => self.aside.as_mut()?.file_mut(key),
        }
    }

    pub fn remove_file(&mut self, key: u64) {
        self.files.retain(|f| f.key != key);
        if let Some(aside) = &mut self.aside {
            aside.remove_file(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, seen: Privacy) -> Draft {
        let mut draft = Draft::default();
        draft.change(seen, |d| d.text = text.to_owned());
        draft
    }

    fn message(protection: Protection) -> MessageView {
        MessageView {
            id: MessageId::new("m1").unwrap(),
            channel: ChannelId::new("c1").unwrap(),
            author: UserId::new("u1").unwrap(),
            masquerade_name: None,
            content: "old".into(),
            system: None,
            created_at: 0,
            edited_at: None,
            replies: vec![],
            mentions: vec![],
            attachments: vec![],
            embeds: vec![],
            reactions: vec![],
            pinned: false,
            protection,
            delivery: Delivery::Sent,
            expires_at: None,
        }
    }

    #[test]
    fn i3_words_written_encrypted_need_a_decision_in_clear() {
        let mut draft = typed("secret", Privacy::Encrypted);
        assert!(!draft.needs_consent(Privacy::Encrypted));
        assert!(draft.needs_consent(Privacy::Clear));
        // More words do not make the first ones public.
        draft.change(Privacy::Clear, |d| d.text.push_str(" more"));
        assert!(draft.needs_consent(Privacy::Clear));
        draft.consent();
        assert!(!draft.needs_consent(Privacy::Clear));
        // An empty field forgets the past.
        let mut draft = typed("secret", Privacy::Encrypted);
        draft.change(Privacy::Clear, |d| d.text.clear());
        draft.change(Privacy::Clear, |d| d.text.push('x'));
        assert!(!draft.needs_consent(Privacy::Clear));
        // The text of an encrypted message is as secret as a new one.
        let mut draft = Draft::default();
        draft.start_edit(&message(Protection::Encrypted));
        assert!(draft.needs_consent(Privacy::Clear));
    }

    #[test]
    fn editing_keeps_the_text_written_before() {
        let mut draft = typed("first", Privacy::Clear);
        draft.start_edit(&message(Protection::Clear));
        assert_eq!(draft.text, "old");
        draft.start_edit(&message(Protection::Clear));
        draft.stop_context();
        assert_eq!(draft.text, "first");

        draft.start_edit(&message(Protection::Clear));
        let sent = draft.take();
        assert!(sent.editing.is_some());
        assert_eq!(draft.text, "first");
        draft.give_back(sent, false);
        assert_eq!(draft.text, "old");
        draft.stop_context();
        assert_eq!(draft.text, "first");
    }

    #[test]
    fn a_refused_message_and_the_next_words_both_stay() {
        let mut draft = typed("one", Privacy::Encrypted);
        let refused = draft.take();
        draft.change(Privacy::Clear, |d| d.text = "two".into());
        draft.give_back(refused.clone(), false);
        assert_eq!(draft.text, "one\ntwo");
        assert!(draft.needs_consent(Privacy::Clear));

        let mut draft = Draft::default();
        draft.start_edit(&message(Protection::Clear));
        draft.give_back(refused, false);
        assert_eq!(draft.text, "old");
        draft.stop_context();
        assert_eq!(draft.text, "one");
    }

    #[test]
    fn i8_a_second_try_after_a_lost_answer_is_the_same_message() {
        let id = |name: &str| RequestId::new(name);
        let mut draft = typed("one", Privacy::Clear);
        assert_eq!(draft.request(|| id("a")), id("a"));
        let sent = draft.take();
        draft.give_back(sent.clone(), true);
        assert_eq!(draft.request(|| id("b")), id("a"));
        // Another text is another message.
        draft.change(Privacy::Clear, |d| d.text.push('!'));
        assert_eq!(draft.request(|| id("b")), id("b"));
        let mut draft = Draft::default();
        draft.give_back(sent, false);
        assert_eq!(draft.request(|| id("c")), id("c"));
    }
}
