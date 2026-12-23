//! Text area, files and emojis of a conversation.
use crate::api;
use crate::draft::{Draft, PendingFile};
use crate::i18n::fill;
use crate::rich::{custom_emoji, summary};
use crate::security;
use crate::state::{Ui, ui};
use crate::text::{file_size, safe_name};
use crate::widgets::*;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;
use wasm_bindgen::JsCast as _;

pub const EMOJIS: [&str; 48] = [
    "😀", "😂", "🙂", "😉", "😍", "😘", "😎", "🤔", "😐", "🙄", "😴", "😢", "😭", "😡", "😱", "🥳",
    "🤯", "🤗", "🤝", "👍", "👎", "👏", "🙏", "💪", "👀", "👋", "✌️", "🤞", "❤️", "💔", "🔥", "✨",
    "🎉", "✅", "❌", "⚠️", "❓", "❗", "💡", "🔒", "🦦", "🐱", "🐶", "☕", "🍕", "🎂", "🚀", "🌍",
];

const TYPING_EVERY_MS: f64 = 4_000.0;

pub fn composer(
    id: ChannelId,
    view: Memo<Option<ChannelView>>,
    security: Memo<ConversationSecurity>,
) -> AnyView {
    let ui = ui();
    let can_send = Memo::new(move |_| view.with(|c| c.as_ref().is_some_and(|c| c.abilities.send)));
    (move || {
        if can_send.get() {
            editor(id.clone(), view, security)
        } else {
            footer()
                .class("composer glass")
                .child((
                    security::composer_line(security),
                    p().class("hint").child(ui.t(|t| t.cannot_send)),
                ))
                .into_any()
        }
    })
    .into_any()
}

fn editor(
    id: ChannelId,
    view: Memo<Option<ChannelView>>,
    security: Memo<ConversationSecurity>,
) -> AnyView {
    let ui = ui();
    let draft = Memo::new({
        let id = id.clone();
        move |_| {
            ui.drafts
                .with(|all| all.get(&id).cloned().unwrap_or_default())
        }
    });
    let change = {
        let id = id.clone();
        Callback::new(move |edit: Box<dyn Fn(&mut Draft)>| {
            ui.edit_draft(&id, |draft| edit(draft));
        })
    };
    let emoji_open = RwSignal::new(false);
    let keep_metadata = RwSignal::new(false);
    let input_node = NodeRef::<Textarea>::new();
    let typed_at = StoredValue::new(0.0);
    let blocked = Memo::new(move |_| security.with(|s| s.block.is_some()));
    let seen = Memo::new(move |_| security.with(|s| s.state.next_message()));
    let consent = Memo::new(move |_| draft.with(|d| d.needs_consent(seen.get())));
    let text = Memo::new(move |_| draft.with(|d| d.text.clone()));
    let over = Memo::new(move |_| {
        let limit = ui.limits.with(|l| l.map_or(2_000, |l| l.message_length)) as usize;
        text.with(|t| t.trim().len().saturating_sub(limit))
    });
    let not_ready = Memo::new(move |_| {
        draft.with(|d| {
            let waiting = d.files.iter().any(|f| f.receipt.is_none());
            // An edition never makes a message empty: "delete" exists for that.
            let nothing = d.editing.is_some() && d.text.trim().is_empty();
            waiting || nothing || d.is_empty()
        }) || over.get() > 0
            || blocked.get()
            || consent.get()
    });

    // The height follows the text.
    Effect::new(move |_| {
        text.with(|_| ());
        if let Some(element) = input_node.get() {
            let style = web_sys::HtmlElement::style(&element);
            let _ = style.set_property("height", "auto");
            let _ = style.set_property("height", &format!("{}px", element.scroll_height() + 2));
        }
    });

    let send = {
        let id = id.clone();
        move || {
            if !not_ready.get_untracked() {
                send_draft(ui, &id);
            }
        }
    };
    let send_key = send.clone();
    let add = {
        let id = id.clone();
        move |files| add_files(ui, &id, files, keep_metadata.get_untracked())
    };
    let (paste, drop_in, pick) = (add.clone(), add.clone(), add);
    let typing_id = id.clone();
    let last_mine = id;

    footer()
        .class("composer glass")
        .on(ev::dragover, |e| e.prevent_default())
        .on(ev::drop, move |e| {
            e.prevent_default();
            if let Some(files) = e.data_transfer().and_then(|d| d.files()) {
                drop_in(list_files(&files));
            }
        })
        .child((
            security::composer_line(security),
            move || {
                consent.get().then(|| {
                    div().class("notice danger").role("alert").child((
                        p().child(ui.t(|t| t.consent_clear)),
                        text_button(Tone::Danger, ui.t(|t| t.consent_clear_accept), move || {
                            change.run(Box::new(Draft::consent));
                        }),
                    ))
                })
            },
            context_line(ui, draft, change, seen),
            pending_files(ui, draft, change, keep_metadata),
            move || {
                emoji_open.get().then(|| {
                    emoji_grid(ui, move |emoji| {
                        let text = match emoji {
                            ReactionEmoji::Unicode(text) => text,
                            ReactionEmoji::Custom(id) => format!(":{id}:"),
                        };
                        change.run(Box::new(move |d| d.text.push_str(&text)));
                        emoji_open.set(false);
                        crate::dialogs::focus_by_id("composer");
                    })
                })
            },
            div().class("composer-row").child((
                move || {
                    let pick = pick.clone();
                    let allowed = view.with(|c| c.as_ref().is_some_and(|c| c.abilities.attach))
                        && (security.with(|s| s.state.next_message() == Privacy::Clear)
                            || ui.has(Feature::EncryptedFiles))
                        && draft.with(|d| d.editing.is_none());
                    allowed.then(|| {
                        label()
                            .class("icon-button")
                            .title(ui.t(|t| t.attach))
                            .child((
                                icon(Icon::Plus),
                                span().class("visually-hidden").child(ui.t(|t| t.attach)),
                                input()
                                    .r#type("file")
                                    .multiple(true)
                                    .class("visually-hidden")
                                    .on(ev::change, move |e| pick(take_files(&e))),
                            ))
                    })
                },
                textarea()
                    .id("composer")
                    .rows("1")
                    .node_ref(input_node)
                    .dir("auto")
                    // The browser must not write the draft on the disk, and its
                    // spell checker can use an external service.
                    .attr("autocomplete", "off")
                    .attr("spellcheck", move || {
                        (seen.get() == Privacy::Clear).to_string()
                    })
                    .attr("aria-describedby", "privacy-state")
                    .aria_label(move || {
                        let name = view
                            .with(|c| c.as_ref().map(|c| ui.channel_name(c)).unwrap_or_default());
                        fill(ui.texts().message_to, name)
                    })
                    .placeholder(move || {
                        let name = view
                            .with(|c| c.as_ref().map(|c| ui.channel_name(c)).unwrap_or_default());
                        fill(ui.texts().message_to, name)
                    })
                    .prop("value", text)
                    .on(ev::input, move |e| {
                        let value = event_target_value(&e);
                        change.run(Box::new(move |d| d.text.clone_from(&value)));
                        tell_typing(ui, &typing_id, typed_at);
                    })
                    .on(ev::paste, move |e: web_sys::ClipboardEvent| {
                        let files = e
                            .clipboard_data()
                            .and_then(|d| d.files())
                            .map(|l| list_files(&l))
                            .unwrap_or_default();
                        if !files.is_empty() {
                            e.prevent_default();
                            paste(files);
                        }
                    })
                    .on(ev::keydown, move |e| {
                        // Enter also confirms a word in an input method.
                        if e.is_composing() {
                            return;
                        }
                        match e.key().as_str() {
                            "Enter" if !e.shift_key() => {
                                e.prevent_default();
                                send_key();
                            }
                            "Escape" => change.run(Box::new(Draft::stop_context)),
                            "ArrowUp" if text.with_untracked(String::is_empty) => {
                                if let Some(message) = last_own_message(ui, &last_mine) {
                                    e.prevent_default();
                                    change.run(Box::new(move |d| d.start_edit(&message)));
                                }
                            }
                            _ => {}
                        }
                    }),
                icon_button(Icon::Smile, ui.t(|t| t.emoji), move || {
                    emoji_open.update(|open| *open = !*open);
                }),
                button()
                    .r#type("button")
                    .class("button primary send")
                    .disabled(move || not_ready.get())
                    .on(ev::click, move |_| send())
                    .child((
                        icon(Icon::Send),
                        span().child(move || {
                            let t = ui.texts();
                            if draft.with(|d| d.editing.is_some()) {
                                t.save
                            } else {
                                t.send
                            }
                        }),
                    )),
            )),
            move || {
                let over = over.get();
                (over > 0).then(|| {
                    p().class("form-error")
                        .role("status")
                        .child(fill(ui.texts().text_too_long, over))
                })
            },
        ))
        .into_any()
}

fn last_own_message(ui: Ui, channel: &ChannelId) -> Option<MessageView> {
    ui.rows.with_untracked(|rows| {
        rows.iter().rev().find_map(|row| {
            row.message.with_untracked(|m| {
                let ok = m.channel == *channel
                    && m.system.is_none()
                    && m.delivery == Delivery::Sent
                    && !matches!(m.protection, Protection::Undecryptable(_))
                    && ui.me.with_untracked(|me| me.as_ref() == Some(&m.author));
                ok.then(|| m.clone())
            })
        })
    })
}

fn send_draft(ui: Ui, channel: &ChannelId) {
    let expected_privacy = ui.seen_privacy(channel);
    let taken = ui
        .drafts
        .try_update(|all| {
            let draft = all.get_mut(channel)?;
            let request = draft.request(api::new_request_id)?;
            Some((draft.take(), request))
        })
        .flatten();
    let Some((draft, request)) = taken else {
        return;
    };
    let content = draft.text.trim().to_owned();
    let command = match &draft.editing {
        Some(message) => Command::EditMessage {
            message: message.clone(),
            content,
            expected_privacy,
        },
        None => Command::SendMessage {
            request,
            channel: channel.clone(),
            content,
            replies: draft.reply.clone().into_iter().collect(),
            mention_replied: draft.mention,
            uploads: draft
                .files
                .iter()
                .filter_map(|f| f.receipt.as_ref().map(|r| r.id.clone()))
                .collect(),
            expected_privacy,
        },
    };
    let channel = channel.clone();
    ui.spawn(async move {
        let crossing = ui.crossing();
        match api::send(ui, command).await {
            Ok(reply) => {
                if let Reply::Queued(message) = reply {
                    ui.show_queued(*message);
                }
                crossing.replay();
            }
            Err(error) => {
                let unsure = error.code == ErrorCode::Offline;
                ui.drafts.update(|all| {
                    all.entry(channel).or_default().give_back(draft, unsure);
                });
                ui.refused(&error);
            }
        }
    });
}

fn tell_typing(ui: Ui, channel: &ChannelId, last: StoredValue<f64>) {
    let allowed = ui
        .settings
        .with_untracked(|s| match ui.seen_privacy(channel) {
            Privacy::Clear => s.typing_in_clear,
            Privacy::Encrypted => s.typing_in_encrypted,
        });
    let now = js_sys::Date::now();
    if allowed && now - last.get_value() > TYPING_EVERY_MS {
        last.set_value(now);
        let command = Command::Typing {
            channel: channel.clone(),
            active: true,
        };
        // A failure here is not worth a message to the user.
        ui.spawn(async move { drop(api::send(ui, command).await) });
    }
}

fn add_files(ui: Ui, channel: &ChannelId, files: Vec<web_sys::File>, keep_metadata: bool) {
    let limits = ui.limits.get_untracked();
    for file in files {
        let (have, editing) = ui.drafts.with_untracked(|all| {
            all.get(channel)
                .map_or((0, false), |d| (d.files.len(), d.editing.is_some()))
        });
        // An edition changes only the text.
        if editing {
            return;
        }
        if let Some(limits) = limits {
            let t = ui.texts();
            if have >= limits.attachments as usize {
                ui.toast(fill(t.too_many_files, limits.attachments), true);
                return;
            }
            if file.size() > limits.attachment_bytes as f64 {
                ui.toast(fill(t.file_too_big, safe_name(&file.name()).text), true);
                continue;
            }
        }
        let key = ui.next_key();
        let pending = PendingFile {
            key,
            name: file.name(),
            size: file.size() as u64,
            receipt: None,
        };
        ui.edit_draft(channel, |draft| draft.files.push(pending));
        let channel = channel.clone();
        ui.spawn(async move {
            let result = api::upload(ui, file, keep_metadata).await;
            let mut orphan = None;
            ui.drafts.update(|all| {
                let draft = all.get_mut(&channel);
                match (&result, draft) {
                    (Ok(receipt), draft) => match draft.and_then(|d| d.file_mut(key)) {
                        Some(file) => file.receipt = Some(receipt.clone()),
                        // The user removed the file during the copy.
                        None => orphan = Some(receipt.id.clone()),
                    },
                    (Err(_), Some(draft)) => draft.remove_file(key),
                    (Err(_), None) => {}
                }
            });
            if let Some(upload) = orphan {
                ui.act(Command::DiscardUpload { upload });
            }
            if let Err(error) = result {
                ui.fail(&error);
            }
        });
    }
}

type Edit = Callback<Box<dyn Fn(&mut Draft)>>;

fn context_line(ui: Ui, draft: Memo<Draft>, change: Edit, privacy: Memo<Privacy>) -> AnyView {
    let editing = Memo::new(move |_| draft.with(|d| d.editing.is_some()));
    let reply = Memo::new(move |_| draft.with(|d| d.reply.clone()));
    let mention = Memo::new(move |_| draft.with(|d| d.mention));
    (move || {
        let stop = icon_button(Icon::Close, ui.t(|t| t.cancel), move || {
            change.run(Box::new(Draft::stop_context));
        });
        if editing.get() {
            return Some(
                div()
                    .class("context")
                    .child((span().class("grow").child(ui.t(|t| t.editing)), stop))
                    .into_any(),
            );
        }
        let message = ui.find_message(&reply.get()?)?;
        Some(
            div()
                .class("context")
                .child((
                    span().class("grow ellipsis").child((
                        strong().child(fill(ui.texts().replying_to, ui.name(&message.author))),
                        " ",
                        summary(&message.content),
                    )),
                    // Stoat tells the author. It must not know the replies of an
                    // encrypted conversation.
                    move || {
                        (privacy.get() == Privacy::Clear).then(|| {
                            toggle(
                                ui.t(|t| t.mention_author),
                                move || mention.get(),
                                move |on| change.run(Box::new(move |d| d.mention = on)),
                            )
                        })
                    },
                    stop,
                ))
                .into_any(),
        )
    })
    .into_any()
}

fn pending_files(
    ui: Ui,
    draft: Memo<Draft>,
    change: Edit,
    keep_metadata: RwSignal<bool>,
) -> AnyView {
    let files = Memo::new(move |_| draft.with(|d| d.files.clone()));
    (
        ul().class("pending").child(move || {
            files
                .get()
                .into_iter()
                .map(|file| {
                    let key = file.key;
                    let id = file.receipt.as_ref().map(|r| r.id.clone());
                    let not_cleaned = file
                        .receipt
                        .as_ref()
                        .is_some_and(|r| r.metadata == FileMetadata::NotRemoved);
                    li().child((
                        icon(Icon::File),
                        name_view(&file.name),
                        span()
                            .class("hint")
                            .child(move || file_size(file.size, ui.french())),
                        not_cleaned.then(|| {
                            span()
                                .class("note warn")
                                .role("alert")
                                .child(ui.t(|t| t.metadata_not_removed))
                        }),
                        file.receipt
                            .is_none()
                            .then(|| span().class("hint").child(ui.t(|t| t.loading))),
                        icon_button(Icon::Close, ui.t(|t| t.remove), move || {
                            change.run(Box::new(move |d| d.files.retain(|f| f.key != key)));
                            if let Some(upload) = id.clone() {
                                ui.act(Command::DiscardUpload { upload });
                            }
                        }),
                    ))
                })
                .collect_view()
        }),
        // The choice applies to the files added after it.
        toggle(
            ui.t(|t| t.keep_metadata),
            move || keep_metadata.get(),
            move |on| keep_metadata.set(on),
        ),
    )
        .into_any()
}

pub fn emoji_grid(ui: Ui, pick: impl Fn(ReactionEmoji) + Clone + 'static) -> AnyView {
    let custom = ui
        .emojis
        .with_untracked(|all| all.values().cloned().collect::<Vec<_>>());
    // A message can also show the emoji of a server that the user is not in.
    let custom = ui.servers.with_untracked(|servers| {
        custom
            .into_iter()
            .filter(|e| servers.iter().any(|s| e.server.as_ref() == Some(&s.id)))
            .collect::<Vec<_>>()
    });
    let pick_custom = pick.clone();
    div()
        .class("emoji-grid")
        .role("group")
        .aria_label(ui.t(|t| t.emoji))
        .child((
            EMOJIS
                .map(|text| {
                    let pick = pick.clone();
                    button()
                        .r#type("button")
                        .on(ev::click, move |_| {
                            pick(ReactionEmoji::Unicode(text.to_owned()));
                        })
                        .child(text)
                })
                .into_iter()
                .collect_view(),
            custom
                .into_iter()
                .map(|emoji| {
                    let pick = pick_custom.clone();
                    let id = emoji.id.clone();
                    button()
                        .r#type("button")
                        .aria_label(safe_name(&emoji.name).text)
                        .on(ev::click, move |_| pick(ReactionEmoji::Custom(id.clone())))
                        .child(custom_emoji(ui, emoji.id, false))
                })
                .collect_view(),
        ))
        .into_any()
}

/// Puts the letters typed outside a field into the composer.
pub fn focus_on_typing(event: &web_sys::KeyboardEvent) {
    let plain = event.key().chars().count() == 1
        && event.key() != " "
        && !event.ctrl_key()
        && !event.meta_key()
        && !event.alt_key();
    let free = document().active_element().is_none_or(|element| {
        element.dyn_ref::<web_sys::HtmlInputElement>().is_none()
            && element.dyn_ref::<web_sys::HtmlTextAreaElement>().is_none()
            && element.tag_name() != "SELECT"
            && element.closest("dialog").ok().flatten().is_none()
    });
    if plain && free {
        crate::dialogs::focus_by_id("composer");
    }
}
