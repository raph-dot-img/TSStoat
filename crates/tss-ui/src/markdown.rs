//! Markdown to typed nodes. HTML in a message stays visible text.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use tss_ipc::{ChannelId, EmojiId, UserId};

/// Deeper blocks are shown at this depth, so that a message cannot exhaust the
/// stack of the page.
const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading(u8, Vec<Inline>),
    Quote(Vec<Block>),
    Code(String),
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Code(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strike(Vec<Inline>),
    Link(SafeUrl, Vec<Inline>),
    Break,
    Mention(UserId),
    Channel(ChannelId),
    Emoji(EmojiId),
}

/// An address that starts with `http:`, `https:` or `mailto:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeUrl(String);

/// In bytes.
const MAX_URL_LEN: usize = 2048;

impl SafeUrl {
    pub fn new(raw: &str) -> Option<Self> {
        let lower = raw.get(..8.min(raw.len())).map(str::to_ascii_lowercase);
        let lower = lower.unwrap_or_default();
        let known = ["http://", "https://", "mailto:"]
            .iter()
            .any(|scheme| lower.starts_with(scheme) && raw.len() > scheme.len());
        let clean = !raw.contains(|c: char| c.is_control() || c.is_whitespace() || c == '\\');
        (known && clean && raw.len() <= MAX_URL_LEN).then(|| Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

enum Frame {
    Blocks(BlockKind, Vec<Block>),
    Items(Option<u64>, Vec<Vec<Block>>),
    Inlines(InlineKind, Vec<Inline>),
    Code(String),
    /// Too deep: its children go to the parent.
    Skipped,
}

enum BlockKind {
    Root,
    Quote,
    Item,
}

enum InlineKind {
    Paragraph,
    /// Text of a tight list item, which has no paragraph of its own.
    Implicit,
    Heading(u8),
    Emphasis,
    Strong,
    Strike,
    Link(Option<SafeUrl>, String),
}

pub fn parse(source: &str) -> Vec<Block> {
    let mut builder = Builder(vec![Frame::Blocks(BlockKind::Root, Vec::new())]);
    for event in Parser::new_ext(source, Options::ENABLE_STRIKETHROUGH) {
        builder.event(event);
    }
    builder.finish()
}

struct Builder(Vec<Frame>);

impl Builder {
    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => self.text(&text),
            Event::Code(code) => self.inline(Inline::Code(code.into_string())),
            Event::SoftBreak | Event::HardBreak => self.inline(Inline::Break),
            Event::Rule => {
                self.close_implicit();
                self.block(Block::Rule);
            }
            // These need options that we do not enable.
            Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::FootnoteReference(_)
            | Event::TaskListMarker(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        let frame = match tag {
            Tag::Paragraph | Tag::HtmlBlock => Frame::Inlines(InlineKind::Paragraph, Vec::new()),
            Tag::Heading { level, .. } => {
                Frame::Inlines(InlineKind::Heading(level as u8), Vec::new())
            }
            Tag::BlockQuote(_) => Frame::Blocks(BlockKind::Quote, Vec::new()),
            Tag::CodeBlock(kind) => {
                let _: CodeBlockKind<'_> = kind;
                Frame::Code(String::new())
            }
            Tag::List(start) => Frame::Items(start, Vec::new()),
            Tag::Item => Frame::Blocks(BlockKind::Item, Vec::new()),
            Tag::Emphasis => Frame::Inlines(InlineKind::Emphasis, Vec::new()),
            Tag::Strong => Frame::Inlines(InlineKind::Strong, Vec::new()),
            Tag::Strikethrough => Frame::Inlines(InlineKind::Strike, Vec::new()),
            // An image from the web would tell its server that the message was
            // read. It becomes a link.
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => Frame::Inlines(
                InlineKind::Link(SafeUrl::new(&dest_url), dest_url.into_string()),
                Vec::new(),
            ),
            _ => Frame::Skipped,
        };
        let is_block = matches!(
            &frame,
            Frame::Blocks(..)
                | Frame::Items(..)
                | Frame::Code(_)
                | Frame::Inlines(InlineKind::Paragraph | InlineKind::Heading(_), _)
        );
        if is_block {
            self.close_implicit();
        }
        // An item must keep its list as parent, and both count in the depth.
        let too_deep = self.0.len() >= MAX_DEPTH
            && matches!(
                frame,
                Frame::Blocks(BlockKind::Quote, _)
                    | Frame::Items(..)
                    | Frame::Inlines(
                        InlineKind::Emphasis | InlineKind::Strong | InlineKind::Strike,
                        _
                    )
            );
        let orphan_item = matches!(frame, Frame::Blocks(BlockKind::Item, _))
            && !matches!(self.0.last(), Some(Frame::Items(..)));
        self.0.push(if too_deep || orphan_item {
            Frame::Skipped
        } else {
            frame
        });
    }

    fn end(&mut self, tag: TagEnd) {
        if matches!(tag, TagEnd::Item | TagEnd::BlockQuote(_) | TagEnd::List(_)) {
            self.close_implicit();
        }
        let Some(frame) = self.0.pop() else { return };
        self.close(frame);
    }

    fn close(&mut self, frame: Frame) {
        match frame {
            Frame::Skipped => {}
            Frame::Code(mut code) => {
                if code.ends_with('\n') {
                    code.pop();
                }
                self.block(Block::Code(code));
            }
            Frame::Items(start, items) => self.block(Block::List { start, items }),
            Frame::Blocks(BlockKind::Quote, blocks) => self.block(Block::Quote(blocks)),
            Frame::Blocks(BlockKind::Item, blocks) => {
                if let Some(Frame::Items(_, items)) = self.0.last_mut() {
                    items.push(blocks);
                }
            }
            Frame::Blocks(BlockKind::Root, blocks) => {
                self.0.push(Frame::Blocks(BlockKind::Root, blocks));
            }
            Frame::Inlines(kind, inlines) => {
                let inlines = if matches!(kind, InlineKind::Link(..)) {
                    without_links(inlines)
                } else {
                    expand(inlines)
                };
                match kind {
                    InlineKind::Paragraph | InlineKind::Implicit => {
                        if !inlines.is_empty() {
                            self.block(Block::Paragraph(inlines));
                        }
                    }
                    InlineKind::Heading(level) => self.block(Block::Heading(level, inlines)),
                    InlineKind::Emphasis => self.inline(Inline::Emphasis(inlines)),
                    InlineKind::Strong => self.inline(Inline::Strong(inlines)),
                    InlineKind::Strike => self.inline(Inline::Strike(inlines)),
                    InlineKind::Link(Some(url), mut label) if !label.is_empty() => {
                        let text = if inlines.is_empty() {
                            vec![Inline::Text(std::mem::take(&mut label))]
                        } else {
                            inlines
                        };
                        self.inline(Inline::Link(url, text));
                    }
                    // A refused address stays visible, but is not a link.
                    InlineKind::Link(_, target) => {
                        for inline in inlines {
                            self.inline(inline);
                        }
                        self.inline(Inline::Text(format!(" ({target})")));
                    }
                }
            }
        }
    }

    fn close_implicit(&mut self) {
        if matches!(self.0.last(), Some(Frame::Inlines(InlineKind::Implicit, _)))
            && let Some(frame) = self.0.pop()
        {
            self.close(frame);
        }
    }

    fn block(&mut self, block: Block) {
        for frame in self.0.iter_mut().rev() {
            if let Frame::Blocks(_, blocks) = frame {
                blocks.push(block);
                return;
            }
        }
    }

    fn text(&mut self, text: &str) {
        if let Some(Frame::Code(code)) = self.0.last_mut() {
            code.push_str(text);
        } else {
            self.inline(Inline::Text(text.to_owned()));
        }
    }

    fn inline(&mut self, inline: Inline) {
        let open = self
            .0
            .iter()
            .rposition(|frame| !matches!(frame, Frame::Skipped));
        match open.and_then(|index| self.0.get_mut(index)) {
            Some(Frame::Inlines(_, inlines)) => match (inlines.last_mut(), inline) {
                (Some(Inline::Text(last)), Inline::Text(next)) => last.push_str(&next),
                (_, inline) => inlines.push(inline),
            },
            _ => self
                .0
                .push(Frame::Inlines(InlineKind::Implicit, vec![inline])),
        }
    }

    fn finish(mut self) -> Vec<Block> {
        while self.0.len() > 1 {
            if let Some(frame) = self.0.pop() {
                self.close(frame);
            }
        }
        match self.0.pop() {
            Some(Frame::Blocks(_, blocks)) => blocks,
            _ => Vec::new(),
        }
    }
}

/// An image or an address inside the text of a link is not a second link: the
/// user could not know which of the two addresses a click opens.
fn without_links(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Link(_, label) => out.extend(label),
            Inline::Emphasis(inner) => out.push(Inline::Emphasis(without_links(inner))),
            Inline::Strong(inner) => out.push(Inline::Strong(without_links(inner))),
            Inline::Strike(inner) => out.push(Inline::Strike(without_links(inner))),
            other => out.push(other),
        }
    }
    out
}

/// Finds mentions, emojis and bare addresses in the text nodes.
fn expand(inlines: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::with_capacity(inlines.len());
    for inline in inlines {
        match inline {
            Inline::Text(text) => expand_text(&text, &mut out),
            other => out.push(other),
        }
    }
    out
}

fn expand_text(text: &str, out: &mut Vec<Inline>) {
    let mut plain = 0;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let found = match c {
            '<' => reference(rest),
            ':' => emoji(rest),
            'h' | 'H' if starts_word(&text[..at]) => bare_url(rest),
            _ => None,
        };
        if let Some((inline, len)) = found {
            if plain < at {
                out.push(Inline::Text(text[plain..at].to_owned()));
            }
            out.push(inline);
            at += len;
            plain = at;
        } else {
            at += c.len_utf8();
        }
    }
    if plain < text.len() {
        out.push(Inline::Text(text[plain..].to_owned()));
    }
}

/// The address in `blob:http://x` or `xhttp://x` is not an address alone.
fn starts_word(before: &str) -> bool {
    !before.ends_with(|c: char| c.is_alphanumeric() || matches!(c, ':' | '/' | '@'))
}

/// Stoat identifiers are ULIDs: 26 letters and digits.
fn ulid(text: &str) -> Option<&str> {
    text.get(..26)
        .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn reference(text: &str) -> Option<(Inline, usize)> {
    let kind = text.as_bytes().get(1)?;
    let id = ulid(text.get(2..)?)?;
    if text.as_bytes().get(28) != Some(&b'>') {
        return None;
    }
    let inline = match kind {
        b'@' => Inline::Mention(UserId::new(id)?),
        b'#' => Inline::Channel(ChannelId::new(id)?),
        _ => return None,
    };
    Some((inline, 29))
}

fn emoji(text: &str) -> Option<(Inline, usize)> {
    let id = ulid(text.get(1..)?)?;
    (text.as_bytes().get(27) == Some(&b':')).then_some(())?;
    Some((Inline::Emoji(EmojiId::new(id)?), 28))
}

fn bare_url(text: &str) -> Option<(Inline, usize)> {
    // The scheme first: scanning at each `h` of a long text would be slow.
    let is_address = ["http://", "https://"].iter().any(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    if !is_address {
        return None;
    }
    let end = text
        .char_indices()
        .take(MAX_URL_LEN + 1)
        .find(|(_, c)| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"'))
        .map(|(at, _)| at);
    let end = match end {
        Some(end) => end,
        None if text.len() <= MAX_URL_LEN => text.len(),
        None => return None,
    };
    // A control character inside an address hides where it really goes.
    if text[end..].starts_with(|c: char| c.is_control() && !c.is_whitespace()) {
        return None;
    }
    let mut url = text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
    // "(see https://a.example)" must not take the parenthesis.
    let mut extra = url
        .matches(')')
        .count()
        .saturating_sub(url.matches('(').count());
    while extra > 0 && url.ends_with(')') {
        url = &url[..url.len() - 1];
        extra -= 1;
    }
    let safe = SafeUrl::new(url)?;
    let label = vec![Inline::Text(url.to_owned())];
    Some((Inline::Link(safe, label), url.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn text(value: &str) -> Inline {
        Inline::Text(value.to_owned())
    }

    fn paragraph(source: &str) -> Vec<Inline> {
        match parse(source).as_slice() {
            [Block::Paragraph(inlines)] => inlines.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_link_holds_no_other_link() {
        let url = SafeUrl::new("https://a.example").unwrap();
        for (source, label) in [
            (
                "[![b](https://b.example)](https://a.example)",
                vec![text("b")],
            ),
            (
                "[*https://b.example*](https://a.example)",
                vec![Inline::Emphasis(vec![text("https://b.example")])],
            ),
        ] {
            assert_eq!(paragraph(source), [Inline::Link(url.clone(), label)]);
        }
    }

    #[test]
    fn html_stays_text() {
        for source in [
            "<img src=x onerror=alert(1)>",
            "<script>alert(1)</script>",
            "a <b onclick=x>b</b>",
            "<svg/onload=alert(1)>",
        ] {
            assert_eq!(paragraph(source), [text(source)]);
        }
    }

    #[test]
    fn only_three_schemes_are_links() {
        for bad in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "vbscript:x",
            "//evil.example",
            "/api/command",
            "blob:http://127.0.0.1/x",
            "http://",
            "https://a\u{0}b",
        ] {
            assert!(SafeUrl::new(bad).is_none(), "{bad}");
            let nodes = format!("{:?}", parse(&format!("[x](<{bad}>)")));
            assert!(!nodes.contains("Link"), "{nodes}");
        }
        for good in [
            "http://a.example",
            "HTTPS://a.example/x",
            "mailto:a@b.example",
        ] {
            assert!(SafeUrl::new(good).is_some(), "{good}");
        }
    }

    #[test]
    fn link_and_image_keep_the_real_address() {
        let expected = SafeUrl::new("https://evil.example").unwrap();
        for source in [
            "[bank](https://evil.example)",
            "![bank](https://evil.example)",
        ] {
            assert_eq!(
                paragraph(source),
                [Inline::Link(expected.clone(), vec![text("bank")])]
            );
        }
    }

    #[test]
    fn references_and_bare_addresses() {
        let id = "01HZX2N8R7Q8Z3V8T0WJ2M4K5P";
        assert_eq!(
            paragraph(&format!("hé <@{id}>, <#{id}> :{id}:")),
            [
                text("hé "),
                Inline::Mention(UserId::new(id).unwrap()),
                text(", "),
                Inline::Channel(ChannelId::new(id).unwrap()),
                text(" "),
                Inline::Emoji(EmojiId::new(id).unwrap()),
            ]
        );
        let nodes = paragraph("(see https://a.example/x_(y)).");
        assert_eq!(
            nodes[1],
            Inline::Link(
                SafeUrl::new("https://a.example/x_(y)").unwrap(),
                vec![text("https://a.example/x_(y)")]
            )
        );
    }

    #[test]
    fn blocks() {
        assert_eq!(
            parse("- a\n- b\n\n```rs\nlet x;\n```\n> q"),
            [
                Block::List {
                    start: None,
                    items: vec![
                        vec![Block::Paragraph(vec![text("a")])],
                        vec![Block::Paragraph(vec![text("b")])]
                    ]
                },
                Block::Code("let x;".to_owned()),
                Block::Quote(vec![Block::Paragraph(vec![text("q")])]),
            ]
        );
        assert_eq!(paragraph("a\nb"), [text("a"), Inline::Break, text("b")]);
    }

    fn depth(blocks: &[Block]) -> usize {
        let inner = blocks.iter().map(|block| match block {
            Block::Quote(b) => depth(b),
            Block::List { items, .. } => items.iter().map(|i| depth(i)).max().unwrap_or(0),
            _ => 0,
        });
        1 + inner.max().unwrap_or(0)
    }

    #[test]
    fn nesting_is_bounded_and_text_is_kept() {
        for source in [
            format!("{}deep", "> ".repeat(900)),
            format!("{}deep", "- ".repeat(900)),
            format!("{}deep{}", "*a **b ".repeat(300), "** *".repeat(300)),
        ] {
            let blocks = parse(&source);
            assert!(depth(&blocks) <= MAX_DEPTH + 1);
            assert!(format!("{blocks:?}").contains("deep"));
        }
    }

    /// The rules that hold for any message.
    fn check(blocks: &[Block]) {
        assert!(depth(blocks) <= MAX_DEPTH + 1);
        for block in blocks {
            match block {
                Block::Paragraph(inlines) | Block::Heading(_, inlines) => {
                    check_inlines(inlines, false, 0);
                }
                Block::Quote(inner) => check(inner),
                Block::List { items, .. } => items.iter().for_each(|item| check(item)),
                Block::Code(_) | Block::Rule => {}
            }
        }
    }

    fn check_inlines(inlines: &[Inline], in_link: bool, level: usize) {
        assert!(level <= 2 * MAX_DEPTH);
        for inline in inlines {
            match inline {
                Inline::Link(url, label) => {
                    assert!(!in_link, "a link in a link");
                    assert!(!label.is_empty(), "nobody can see this link");
                    assert_eq!(SafeUrl::new(url.as_str()).as_ref(), Some(url));
                    check_inlines(label, true, level + 1);
                }
                Inline::Emphasis(inner) | Inline::Strong(inner) | Inline::Strike(inner) => {
                    check_inlines(inner, in_link, level + 1);
                }
                _ => {}
            }
        }
    }

    /// Pieces that mean something, mixed with any text.
    fn piece() -> impl Strategy<Value = String> {
        prop_oneof![
            prop::sample::select(vec![
                "> ",
                "- ",
                "1. ",
                "    ",
                "\n",
                "\n\n",
                "# ",
                "```",
                "`",
                "*",
                "**",
                "_",
                "~~",
                "[",
                "](",
                ")",
                "![",
                "<",
                ">",
                "\\",
                "&lt;",
                "&#0;",
                "---",
                "|",
                ":",
                "<@",
                "<#",
                "01HZX2N8R7Q8Z3V8T0WJ2M4K5P",
                "http://",
                "https://a.example",
                "mailto:a@b",
                "javascript:alert(1)",
                "[a]: ",
                "<b>",
                "<!--",
                "\u{202E}",
                "\u{0}",
                "é",
                "🦦",
            ])
            .prop_map(str::to_owned),
            ".{0,8}",
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_000))]

        #[test]
        fn any_message_gives_safe_nodes(pieces in prop::collection::vec(piece(), 0..60)) {
            check(&parse(&pieces.concat()));
        }
    }

    #[test]
    fn a_hostile_text_does_not_freeze_the_page() {
        let size = 64 * 1024;
        for text in [
            format!("http://a{}", ")".repeat(size)),
            "-h".repeat(size / 2),
            "(http://a".repeat(size / 9),
            "http://".repeat(size / 7),
            "<h:".repeat(size / 3),
        ] {
            let start = std::time::Instant::now();
            parse(&text);
            let time = start.elapsed();
            // A quadratic scan takes several seconds here, even when optimised.
            assert!(time.as_millis() < 1_000, "{time:?} {}", &text[..12]);
        }
    }
}
