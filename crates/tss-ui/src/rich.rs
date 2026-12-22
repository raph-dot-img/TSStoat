//! Shows parsed Markdown. Each node becomes an element, never a string of HTML.
use crate::markdown::{Block, Inline, SafeUrl, parse};
use crate::state::{Dialog, Ui, ui};
use crate::text::is_suspicious;
use crate::widgets::*;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;

/// `private` is for the text of an encrypted message: showing it asks the
/// instance for nothing that the page does not know already.
pub fn rich_text(source: &str, private: bool) -> AnyView {
    let ui = ui();
    (
        is_suspicious(source).then(|| {
            p().class("note warn")
                .child((icon(Icon::Warning), ui.t(|t| t.suspicious_text)))
        }),
        blocks(ui, parse(source), private),
    )
        .into_any()
}

fn blocks(ui: Ui, nodes: Vec<Block>, private: bool) -> AnyView {
    nodes
        .into_iter()
        .map(|node| match node {
            Block::Paragraph(content) => p()
                .dir("auto")
                .child(inlines(ui, content, private))
                .into_any(),
            // Real headings would break the outline of the page.
            Block::Heading(level, content) => p()
                .dir("auto")
                .class(if level <= 2 { "md-h big" } else { "md-h" })
                .child(inlines(ui, content, private))
                .into_any(),
            Block::Quote(content) => blockquote().child(blocks(ui, content, private)).into_any(),
            Block::Code(text) => pre()
                .attr("tabindex", "0")
                .child(code().child(text))
                .into_any(),
            Block::Rule => hr().into_any(),
            Block::List { start, items } => {
                let items = items
                    .into_iter()
                    .map(|item| li().child(blocks(ui, item, private)))
                    .collect_view();
                match start {
                    Some(start) => ol().start(start.to_string()).child(items).into_any(),
                    None => ul().child(items).into_any(),
                }
            }
        })
        .collect_view()
        .into_any()
}

fn inlines(ui: Ui, nodes: Vec<Inline>, private: bool) -> AnyView {
    nodes
        .into_iter()
        .map(|node| match node {
            Inline::Text(text) => text.into_any(),
            Inline::Code(text) => code().child(text).into_any(),
            Inline::Emphasis(content) => em().child(inlines(ui, content, private)).into_any(),
            Inline::Strong(content) => strong().child(inlines(ui, content, private)).into_any(),
            Inline::Strike(content) => s().child(inlines(ui, content, private)).into_any(),
            Inline::Break => br().into_any(),
            Inline::Link(url, label) => {
                let mut text = String::new();
                plain(&label, &mut text);
                link(ui, &url, text)
            }
            Inline::Mention(user) => button()
                .r#type("button")
                .class("mention")
                .on(ev::click, {
                    let user = user.clone();
                    move |_| ui.dialog.set(Some(Dialog::Profile(user.clone())))
                })
                .child(("@", user_name(user, ui.server.get_untracked())))
                .into_any(),
            Inline::Channel(id) => button()
                .r#type("button")
                .class("mention")
                .on(ev::click, {
                    let id = id.clone();
                    move |_| {
                        if ui.channels.with_untracked(|all| all.contains_key(&id)) {
                            ui.open(id.clone());
                        }
                    }
                })
                .child(move || {
                    let name = ui.channel(&id).map(|c| ui.channel_name(&c));
                    format!("#{}", name.as_deref().unwrap_or("?"))
                })
                .into_any(),
            Inline::Emoji(id) => custom_emoji(ui, id, private),
        })
        .collect_view()
        .into_any()
}

pub fn custom_emoji(ui: Ui, id: tss_ipc::EmojiId, private: bool) -> AnyView {
    let known = Memo::new({
        let id = id.clone();
        move |_| ui.emojis.with(|all| all.get(&id).cloned())
    });
    (move || match known.get() {
        Some(emoji) => {
            // A request for this picture would tell the instance what the message
            // holds.
            let url = match private {
                true => ui.known_picture(&emoji.media),
                false => ui.picture(&emoji.media).get(),
            };
            let name = format!(":{}:", crate::text::safe_name(&emoji.name).text);
            match url {
                Some(url) => img()
                    .class("emoji")
                    .src(url.as_str().to_owned())
                    .title(name.clone())
                    .alt(name)
                    .into_any(),
                None => name.into_any(),
            }
        }
        None => {
            if !private {
                ui.find_emoji(&id);
            }
            ":?:".into_any()
        }
    })
    .into_any()
}

/// A link opens a dialog that shows the real address.
pub fn link(ui: Ui, url: &SafeUrl, label: String) -> AnyView {
    let target = url.as_str().to_owned();
    button()
        .r#type("button")
        .class("link")
        .on(ev::click, move |_| {
            ui.dialog.set(Some(Dialog::Link(target.clone())));
        })
        .child(bdi().child(label))
        .into_any()
}

fn plain(nodes: &[Inline], out: &mut String) {
    for node in nodes {
        match node {
            Inline::Text(text) | Inline::Code(text) => out.push_str(text),
            Inline::Emphasis(inner)
            | Inline::Strong(inner)
            | Inline::Strike(inner)
            | Inline::Link(_, inner) => plain(inner, out),
            Inline::Break => out.push(' '),
            Inline::Mention(_) => out.push('@'),
            Inline::Channel(_) => out.push('#'),
            Inline::Emoji(_) => out.push('□'),
        }
    }
}

/// One line for a quotation.
pub fn summary(source: &str) -> String {
    let mut out = String::new();
    fn walk(nodes: &[Block], out: &mut String) {
        for node in nodes {
            match node {
                Block::Paragraph(content) | Block::Heading(_, content) => plain(content, out),
                Block::Quote(inner) => walk(inner, out),
                Block::Code(text) => out.push_str(text),
                Block::List { items, .. } => items.iter().for_each(|item| walk(item, out)),
                Block::Rule => {}
            }
            out.push(' ');
        }
    }
    walk(&parse(source), &mut out);
    out.trim().chars().take(140).collect()
}
