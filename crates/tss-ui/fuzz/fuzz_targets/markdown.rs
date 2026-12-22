#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../src/markdown.rs"]
#[allow(dead_code)]
mod markdown;

use markdown::{Block, Inline, SafeUrl, parse};

/// The page builds the nodes with a recursion, so the depth is its stack.
const MAX_DEPTH: usize = 32;

fn blocks(list: &[Block], depth: usize) {
    assert!(depth < MAX_DEPTH);
    for block in list {
        match block {
            Block::Paragraph(text) | Block::Heading(_, text) => inlines(text, false, depth),
            Block::Quote(inner) => blocks(inner, depth + 1),
            Block::List { items, .. } => items.iter().for_each(|item| blocks(item, depth + 1)),
            Block::Code(_) | Block::Rule => {}
        }
    }
}

fn inlines(list: &[Inline], in_link: bool, depth: usize) {
    assert!(depth < MAX_DEPTH);
    for inline in list {
        match inline {
            Inline::Link(url, label) => {
                assert!(!in_link && !label.is_empty());
                assert_eq!(SafeUrl::new(url.as_str()).as_ref(), Some(url));
                let start = url.as_str().to_ascii_lowercase();
                assert!(
                    ["http://", "https://", "mailto:"]
                        .iter()
                        .any(|scheme| start.starts_with(scheme))
                );
                inlines(label, true, depth + 1);
            }
            Inline::Emphasis(inner) | Inline::Strong(inner) | Inline::Strike(inner) => {
                inlines(inner, in_link, depth + 1);
            }
            _ => {}
        }
    }
}

fuzz_target!(|text: &str| blocks(&parse(text), 0));
