//! Report of a message to the moderators of the instance.
//!
//! The moderators cannot read an encrypted message, so the report carries a part of it in clear.
//! The user sees exactly that part before the report leaves. [`Draft`] is the only source of
//! both the preview and the text that is sent, so they cannot differ.

use sha2::{Digest, Sha256};
use tss_ipc::{ApiError, ErrorCode, MessageId, PreviewRef, ReportPreview};
use tss_stoat::model::{ContentReportReason, ReportedContent};
use tss_stoat::{Client, HumanAction, Id};

use crate::views;

/// Longest text that Stoat accepts with a report, in characters.
const MAX_CONTEXT: usize = 1000;
/// Part of an encrypted message that a report reveals at most. The rest is for the comment.
const MAX_TEXT: usize = 500;
/// The same for the names of its files, all together.
const MAX_NAMES: usize = 150;

/// A message that the user wants to report.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    /// Identifier in this program.
    pub local: &'a MessageId,
    /// Identifier at Stoat.
    pub message: &'a Id,
    /// `true` if the moderators see only ciphertext.
    pub encrypted: bool,
    /// Text as this program shows it. Not used for a clear message.
    pub text: Option<&'a str>,
    /// Names of the files, not used for a clear message.
    pub files: &'a [String],
}

/// What a report reveals, fixed before the user decides.
#[derive(Clone, PartialEq, Eq)]
pub struct Draft {
    message: Id,
    preview: ReportPreview,
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(max - 1).collect();
    short.push('…');
    short
}

impl Draft {
    #[must_use]
    pub fn new(subject: Subject<'_>) -> Self {
        let mut revealed_text = None;
        let mut revealed_files = Vec::new();
        if subject.encrypted {
            revealed_text = subject
                .text
                .filter(|text| !text.trim().is_empty())
                .map(|text| cut(text, MAX_TEXT));
            let mut left = MAX_NAMES;
            for name in subject.files {
                // One more for the end of the line.
                let size = name.chars().count() + 1;
                if size > left {
                    break;
                }
                left -= size;
                revealed_files.push(name.clone());
            }
        }

        // The length before each part makes two different contents give two different digests.
        let mut hash = Sha256::new();
        for part in [subject.message.as_str(), subject.local.as_str()]
            .into_iter()
            .chain([if subject.encrypted { "1" } else { "0" }])
            .chain([if revealed_text.is_some() { "1" } else { "0" }])
            .chain(revealed_text.as_deref())
            .chain(revealed_files.iter().map(String::as_str))
        {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        let digest: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self {
            message: subject.message.clone(),
            preview: ReportPreview {
                preview: views::handle::<PreviewRef>(digest),
                message: subject.local.clone(),
                revealed_text,
                revealed_files,
                encrypted: subject.encrypted,
            },
        }
    }

    #[must_use]
    pub fn preview(&self) -> &ReportPreview {
        &self.preview
    }

    /// The text that goes with the report. It is in English, like the forms of Stoat.
    fn context(&self, comment: &str) -> Result<String, ApiError> {
        let mut context = comment.trim().to_owned();
        let mut add = |title: &str, body: &str| {
            if !context.is_empty() {
                context.push_str("\n\n");
            }
            context.push_str(title);
            context.push('\n');
            context.push_str(body);
        };
        if let Some(text) = &self.preview.revealed_text {
            add("Decrypted text, given by the reporter:", text);
        }
        if !self.preview.revealed_files.is_empty() {
            add(
                "Names of the encrypted files:",
                &self.preview.revealed_files.join("\n"),
            );
        }
        // The revealed part always fits. Only a long comment goes over the limit, and cutting it
        // in silence would change what the user wrote.
        if context.chars().count() > MAX_CONTEXT {
            return Err(ErrorCode::TooLarge.into());
        }
        Ok(context)
    }

    /// Sends the report, if `seen` is what the user saw.
    pub async fn submit(
        &self,
        client: &Client,
        seen: &PreviewRef,
        reason: &str,
        comment: &str,
        action: &HumanAction,
    ) -> Result<(), ApiError> {
        if *seen != self.preview.preview {
            return Err(ErrorCode::Conflict.into());
        }
        let content = ReportedContent::Message {
            id: self.message.clone(),
            report_reason: reason_of(reason)?,
        };
        client
            .report_content(&content, &self.context(comment)?, action)
            .await
            .map_err(|error| views::error(&error))
    }
}

/// It holds decrypted text (I7).
impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft")
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

fn reason_of(name: &str) -> Result<ContentReportReason, ApiError> {
    match serde_json::from_value(name.into()) {
        Ok(ContentReportReason::Unknown(_)) | Err(_) => Err(ErrorCode::BadRequest.into()),
        Ok(reason) => Ok(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(encrypted: bool, text: &str, files: &[String]) -> Draft {
        Draft::new(Subject {
            local: &MessageId::new("m1").unwrap(),
            message: &Id::parse("01ARZ3NDEKTSV4RRFFQ69G5FA0").unwrap(),
            encrypted,
            text: Some(text),
            files,
        })
    }

    #[test]
    fn a_clear_message_reveals_nothing_more() {
        let draft = draft(false, "the body", &["a.png".into()]);
        assert_eq!(draft.preview().revealed_text, None);
        assert!(draft.preview().revealed_files.is_empty());
        assert_eq!(draft.context(" why ").unwrap(), "why");
    }

    #[test]
    fn the_preview_is_what_leaves() {
        let names: Vec<String> = (0..9).map(|n| format!("{n}{}", "é".repeat(39))).collect();
        let draft = draft(true, &"é".repeat(5000), &names);
        let shown = draft.preview();
        let context = draft.context(&"c".repeat(270)).unwrap();
        let text = shown.revealed_text.as_deref().unwrap();
        assert_eq!(text.chars().count(), MAX_TEXT);
        assert!(text.ends_with('…'));
        assert!(context.contains(text));
        assert_eq!(shown.revealed_files.len(), 3);
        for name in &names {
            assert_eq!(context.contains(name), shown.revealed_files.contains(name));
        }
        assert_eq!(
            draft.context(&"c".repeat(1000)).unwrap_err().code,
            ErrorCode::TooLarge
        );
    }

    #[test]
    fn another_content_has_another_reference() {
        let one = |text: &str, files: &[&str]| {
            let files: Vec<String> = files.iter().map(ToString::to_string).collect();
            draft(true, text, &files).preview().preview.clone()
        };
        let base = one("a", &["b", "c"]);
        assert_eq!(base, one("a", &["b", "c"]));
        for other in [
            one("ab", &["c"]),
            one("a", &["bc"]),
            one("", &["a", "b", "c"]),
        ] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn i7_debug_output_hides_the_text() {
        assert!(!format!("{:?}", draft(true, "marker", &[])).contains("marker"));
    }

    #[test]
    fn only_known_reasons_leave() {
        assert_eq!(
            reason_of("Harassment").unwrap(),
            ContentReportReason::Harassment
        );
        assert!(reason_of("Because").is_err());
    }
}
