use data_encoding::BASE64URL_NOPAD;

use crate::error::{Result, WireError};

/// First line of an encrypted message, for the users of other clients.
pub const NOTICE_MESSAGE: &str = "🔒 TSStoat · encrypted message";
/// Text of an offer, for the users of other clients. It has no link.
pub const NOTICE_OFFER: &str =
    "🔒 I propose an encrypted conversation with TSStoat (unofficial client).";
pub const ATTACHMENT_NAME: &str = "message.tss";
pub const ATTACHMENT_MEDIA_TYPE: &str = "application/octet-stream";

const PREFIX: &str = "TSS1:";

/// Writes the short form, or `None` if it does not fit in `limit` UTF-8 bytes.
/// In that case, use the long form: the notice, and the envelope as an attachment.
pub fn encode_text(envelope: &[u8], limit: usize) -> Option<String> {
    if envelope.len() > max_short_envelope_len(limit) {
        return None;
    }
    let encoded = BASE64URL_NOPAD.encode(envelope);
    Some(format!("{NOTICE_MESSAGE}\n{PREFIX}{encoded}"))
}

/// Largest envelope that fits in a message of `limit` UTF-8 bytes.
pub fn max_short_envelope_len(limit: usize) -> usize {
    let overhead = NOTICE_MESSAGE.len() + 1 + PREFIX.len();
    limit.saturating_sub(overhead) / 4 * 3 + [0, 0, 1, 2][limit.saturating_sub(overhead) % 4]
}

/// Reads the short form. The first line can be in any language.
///
/// [`WireError::NotTsstoat`] means that this is an ordinary message.
pub fn decode_text(text: &str) -> Result<Vec<u8>> {
    let (_, line) = text.split_once('\n').ok_or(WireError::NotTsstoat)?;
    let rest = line.strip_prefix("TSS").ok_or(WireError::NotTsstoat)?;
    let (version, data) = rest.split_once(':').ok_or(WireError::NotTsstoat)?;
    if version.is_empty() || version.len() > 3 || !version.bytes().all(|c| c.is_ascii_digit()) {
        return Err(WireError::NotTsstoat);
    }
    if version != "1" {
        let version = version.parse().unwrap_or(u8::MAX);
        return Err(WireError::UnsupportedVersion(version));
    }
    BASE64URL_NOPAD
        .decode(data.as_bytes())
        .map_err(|_| WireError::Malformed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_form_uses_the_limit_exactly() {
        for limit in 1_990..2_010 {
            let max = max_short_envelope_len(limit);
            let text = encode_text(&vec![0xff; max], limit).unwrap();
            assert!(text.len() <= limit && text.len() + 2 > limit);
            assert_eq!(decode_text(&text).unwrap(), vec![0xff; max]);
            assert_eq!(encode_text(&vec![0; max + 1], limit), None);
        }
        assert_eq!(max_short_envelope_len(2_000), 1_470);
        assert_eq!(max_short_envelope_len(10), 0);
    }

    /// Messages of the first test builds have a French notice.
    #[test]
    fn any_notice_is_readable() {
        for notice in ["🔒 TSStoat · message chiffré", NOTICE_MESSAGE, ""] {
            assert_eq!(decode_text(&format!("{notice}\nTSS1:AQ")), Ok(vec![1]));
        }
    }

    #[test]
    fn ordinary_text_is_not_an_error_to_show() {
        for text in [
            "",
            "hello",
            "a\nb",
            "TSS1:AQ",
            "x\nTSS:AQ",
            "x\nTSSa:AQ",
            "x\nTSS1",
        ] {
            assert_eq!(decode_text(text), Err(WireError::NotTsstoat), "{text}");
        }
        assert_eq!(
            decode_text("x\nTSS2:whatever"),
            Err(WireError::UnsupportedVersion(2))
        );
        for text in ["x\nTSS1:A", "x\nTSS1:AQ==", "x\nTSS1:AQ\n", "x\nTSS1:é"] {
            assert_eq!(decode_text(text), Err(WireError::Malformed), "{text}");
        }
    }

    #[test]
    fn notices_have_no_link() {
        for notice in [NOTICE_MESSAGE, NOTICE_OFFER] {
            assert!(!notice.contains("http") && !notice.contains("www"));
        }
    }
}
