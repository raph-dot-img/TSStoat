//! Safe display of text that others control.

/// Characters that change the reading order or that nobody can see.
fn is_deceptive(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{034F}' | '\u{061C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{E0000}'..='\u{E007F}')
        || (c.is_control() && c != '\n' && c != '\t')
}

/// A zero-width joiner or a tag is normal inside an emoji.
fn is_emoji_part(previous: Option<char>, c: char) -> bool {
    let after_emoji = previous.is_some_and(|p| {
        matches!(p, '\u{2190}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FAFF}' | '\u{FE0F}' | '\u{E0000}'..='\u{E007F}')
    });
    after_emoji && matches!(c, '\u{200D}' | '\u{E0020}'..='\u{E007F}')
}

/// A name ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeName {
    pub text: String,
    /// The name held deceptive characters. The interface must say so.
    pub suspicious: bool,
}

/// Removes deceptive characters, and tells if there were any.
pub fn safe_name(raw: &str) -> SafeName {
    const MAX_CHARS: usize = 128;
    let mut text = String::with_capacity(raw.len());
    let mut suspicious = false;
    let mut previous = None;
    for c in raw.chars().take(MAX_CHARS) {
        if (is_deceptive(c) && !is_emoji_part(previous, c)) || c == '\n' || c == '\t' {
            suspicious = true;
        } else {
            text.push(c);
        }
        previous = Some(c);
    }
    if text.trim().is_empty() {
        text = "?".to_owned();
        suspicious = true;
    }
    SafeName { text, suspicious }
}

/// A name for a place that holds only text. The mark is part of the text.
pub fn plain_name(raw: &str) -> String {
    let name = safe_name(raw);
    if name.suspicious {
        format!("⚠ {}", name.text)
    } else {
        name.text
    }
}

/// `true` if a text to show contains deceptive characters.
pub fn is_suspicious(raw: &str) -> bool {
    let mut previous = None;
    raw.chars().any(|c| {
        let bad = is_deceptive(c) && !is_emoji_part(previous, c);
        previous = Some(c);
        bad
    })
}

/// First visible letters, for a person without a picture.
pub fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

/// Stable number from 0 to 7, to pick a colour.
pub fn hue(id: &str) -> usize {
    id.bytes()
        .fold(0usize, |sum, b| sum.wrapping_mul(31).wrapping_add(b.into()))
        % 8
}

pub fn file_size(bytes: u64, french: bool) -> String {
    let units = if french {
        ["o", "Ko", "Mo", "Go"]
    } else {
        ["B", "KB", "MB", "GB"]
    };
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < 3 {
        value /= 1000.0;
        unit += 1;
    }
    let text = if unit == 0 {
        format!("{bytes}")
    } else {
        format!("{value:.1}")
    };
    let text = if french { text.replace('.', ",") } else { text };
    format!("{text} {}", units[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deceptive_names_are_cleaned_and_flagged() {
        for (raw, shown) in [
            ("ali\u{202E}ecila", "aliecila"),
            ("ad\u{200B}min", "admin"),
            ("\u{3164}", "?"),
            ("a\nb", "ab"),
            ("", "?"),
        ] {
            let name = safe_name(raw);
            assert_eq!(name.text, shown, "{raw:?}");
            assert!(name.suspicious, "{raw:?}");
        }
    }

    #[test]
    fn honest_names_are_unchanged() {
        for raw in ["Raphaël", "محمد", "日本", "👨‍👩‍👧 family", "🏴󠁧󠁢󠁳󠁣󠁴󠁿", "❤️"]
        {
            let name = safe_name(raw);
            assert_eq!(name.text, raw);
            assert!(!name.suspicious, "{raw}");
            assert!(!is_suspicious(raw));
        }
        assert!(is_suspicious("https://a.example/\u{202E}gpj.exe"));
    }

    #[test]
    fn sizes() {
        assert_eq!(file_size(999, true), "999 o");
        assert_eq!(file_size(1_500, true), "1,5 Ko");
        assert_eq!(file_size(20_000_000, false), "20.0 MB");
    }

    #[test]
    fn initials_ignore_symbols() {
        assert_eq!(initials("🦦 river otter"), "RO");
        assert_eq!(initials("---"), "");
    }
}
