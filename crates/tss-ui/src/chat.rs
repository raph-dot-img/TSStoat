//! One conversation: header, messages, members.
use crate::api::{self, BlobUrl};
use crate::composer;
use crate::draft::Draft;
use crate::i18n::{error_text, fill};
use crate::markdown::SafeUrl;
use crate::rich::{custom_emoji, link, rich_text, summary};
use crate::security;
use crate::shell::menu_button;
use crate::state::{Dialog, Row, Ui, ui};
use crate::text::{file_size, plain_name, safe_name};
use crate::widgets::*;
use leptos::either::Either;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use std::sync::Arc;
use tss_ipc::*;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;

/// Messages of one author closer than this share one heading.
const GROUP_MS: i64 = 5 * 60 * 1000;

pub fn conversation(id: ChannelId) -> AnyView {
    let ui = ui();
    let view = Memo::new({
        let id = id.clone();
        move |_| ui.channel(&id)
    });
    let security = Memo::new(move |_| {
        view.with(|c| c.as_ref().map(|c| c.security.clone()).unwrap_or_default())
    });
    let is_voice = Memo::new(move |_| {
        view.with(|c| {
            c.as_ref()
                .is_some_and(|c| c.kind == ChannelKind::ServerVoice)
        })
    });
    let has_members = Memo::new(move |_| {
        view.with(|c| {
            c.as_ref()
                .is_some_and(|c| c.server.is_some() || c.kind == ChannelKind::Group)
        })
    });
    let kind = Memo::new(move |_| view.with(|c| c.as_ref().map(|c| c.kind)));
    let readers_open = RwSignal::new(false);
    let sheet = NodeRef::<Div>::new();
    let (above, below) = (NodeRef::<Div>::new(), NodeRef::<Div>::new());
    keep_clear(ui, sheet, above, "--above");
    keep_clear(ui, sheet, below, "--below");
    let panel = id.clone();
    div()
        .class("conversation")
        .class(("direct", move || kind.get() == Some(ChannelKind::Direct)))
        .child((
            div().class("sheet").node_ref(sheet).child((
                div().class("above").node_ref(above).child((
                    top_bar(id.clone(), view, security, has_members, readers_open),
                    div()
                        .class("notices")
                        .child(security::notices(id.clone(), security)),
                )),
                move || {
                    if is_voice.get() {
                        return div()
                            .class("page-body")
                            .child(p().child(ui.t(|t| t.voice_out_of_scope)))
                            .into_any();
                    }
                    (
                        timeline(id.clone()),
                        div().class("below").node_ref(below).child((
                            typing_line(id.clone()),
                            chosen_bar(),
                            composer::composer(id.clone(), view, security),
                        )),
                    )
                        .into_any()
                },
            )),
            div().class("beside").child((
                move || {
                    (!is_voice.get())
                        .then(|| security::reader_panel(panel.clone(), view, readers_open))
                },
                move || (has_members.get() && ui.members_open.get()).then(|| member_list(view)),
            )),
        ))
        .into_any()
}

/// The bars float over the messages. The list keeps a free space of their
/// height at each end, so that no message stays hidden.
fn keep_clear(ui: Ui, sheet: NodeRef<Div>, bar: NodeRef<Div>, property: &'static str) {
    Effect::new(move |_| {
        let (Some(sheet), Some(bar)) = (sheet.get(), bar.get()) else {
            return;
        };
        let watched = bar.clone();
        let measure = Closure::<dyn FnMut()>::new(move || {
            let height = format!("{}px", bar.offset_height());
            let style = web_sys::HtmlElement::style(&sheet);
            let _ = style.set_property(property, &height);
            ui.layout.update(|n| *n = n.wrapping_add(1));
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(measure.as_ref().unchecked_ref()) {
            observer.observe(&watched);
            let kept = SendWrapper::new((observer, measure));
            on_cleanup(move || kept.0.disconnect());
        }
    });
}

/// Orders for the messages that a moderator chose.
fn chosen_bar() -> AnyView {
    let ui = ui();
    (move || {
        let count = ui.chosen.with(Vec::len);
        (count > 0).then(|| {
            div()
                .class("chosen-bar row")
                .role("group")
                .aria_label(ui.t(|t| t.select))
                .child((
                    span()
                        .class("grow")
                        .role("status")
                        .child(move || fill(ui.texts().chosen_count, count)),
                    text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
                        ui.chosen.set(Vec::new());
                    }),
                    text_button(Tone::Danger, ui.t(|t| t.delete_chosen), move || {
                        let command = Command::DeleteMessages {
                            messages: ui.chosen.get_untracked(),
                        };
                        ui.confirm(fill(ui.texts().delete_chosen_confirm, count), command);
                    }),
                ))
        })
    })
    .into_any()
}

/// Stoat deletes several messages in one request only in these limits.
const CHOSEN_MAX: usize = 100;
const CHOSEN_AGE_MS: i64 = 7 * 24 * 3600 * 1000;

fn can_choose(ui: Ui, m: &MessageView) -> bool {
    m.delivery == Delivery::Sent
        && js_sys::Date::now() as i64 - m.created_at < CHOSEN_AGE_MS
        && ui.channels.with_untracked(|all| {
            all.get(&m.channel)
                .is_some_and(|c| c.server.is_some() && c.abilities.manage_messages)
        })
}

fn choose(ui: Ui, id: &MessageId) {
    ui.chosen.update(|all| {
        let before = all.len();
        all.retain(|other| other != id);
        if all.len() == before {
            all.push(id.clone());
        }
    });
    if ui.chosen.with_untracked(Vec::len) > CHOSEN_MAX {
        ui.chosen.update(|all| drop(all.pop()));
        ui.toast(fill(ui.texts().chosen_limit, CHOSEN_MAX), true);
    }
}

fn top_bar(
    id: ChannelId,
    view: Memo<Option<ChannelView>>,
    security: Memo<ConversationSecurity>,
    has_members: Memo<bool>,
    readers_open: RwSignal<bool>,
) -> AnyView {
    let ui = ui();
    let name = Memo::new(move |_| {
        view.with(|c| c.as_ref().map(|c| ui.channel_name(c)).unwrap_or_default())
    });
    let (pinned, options) = (id.clone(), id);
    let person = Memo::new(move |_| view.with(|c| c.as_ref().and_then(|c| ui.other_person(c))));
    let is_voice = Memo::new(move |_| {
        view.with(|c| {
            c.as_ref()
                .is_some_and(|c| c.kind == ChannelKind::ServerVoice)
        })
    });
    header()
        .class("top glass")
        .child((
            menu_button(),
            div().class("top-title").child((
                h1().class("ellipsis").child(move || {
                    // The server must not rename the other person.
                    if let Some(user) = person.get() {
                        return user_name(user, None).into_any();
                    }
                    let raw = view.with(|c| c.as_ref().map(|c| c.name.clone()));
                    match raw.filter(|n| !n.is_empty()) {
                        Some(raw) => name_view(&raw).into_any(),
                        None => name.get().into_any(),
                    }
                }),
                move || {
                    view.with(|c| c.as_ref()?.description.clone())
                        .map(|text| p().class("topic ellipsis").child(summary(&text)))
                },
            )),
            span()
                .class(move || if is_voice.get() { "" } else { "only-wide" })
                .child(move || security::badge(ui, security.with(ConversationSecurity::badge))),
            // A voice channel has no panel to open.
            move || {
                (!is_voice.get()).then(|| {
                    button()
                        .r#type("button")
                        .id("readers-button")
                        .class("readers-button")
                        .attr("aria-controls", "readers")
                        .attr("aria-expanded", move || readers_open.get().to_string())
                        .on(ev::click, move |_| {
                            readers_open.update(|open| *open = !*open);
                            if readers_open.get_untracked() {
                                // The panel is only there at the next drawing.
                                request_animation_frame(|| {
                                    crate::dialogs::focus_by_id("readers");
                                });
                            }
                        })
                        .child((
                            move || security::badge(ui, security.with(ConversationSecurity::badge)),
                            icon(Icon::Unfold),
                            span().class("visually-hidden").child(ui.t(|t| t.who_reads)),
                        ))
                })
            },
            move || {
                person.get().map(|user| {
                    icon_button(Icon::People, ui.t(|t| t.profile), move || {
                        ui.dialog.set(Some(Dialog::Profile(user.clone())));
                    })
                })
            },
            icon_button(Icon::Search, ui.t(|t| t.search), move || {
                ui.dialog.set(Some(Dialog::Search));
            }),
            icon_button(Icon::Pin, ui.t(|t| t.pinned), move || {
                ui.dialog.set(Some(Dialog::Pinned(pinned.clone())));
            }),
            icon_button(Icon::Gear, ui.t(|t| t.channel_settings), move || {
                ui.dialog
                    .set(Some(Dialog::ChannelSettings(options.clone())));
            }),
            move || {
                has_members.get().then(|| {
                    icon_button(Icon::People, ui.t(|t| t.members), move || {
                        ui.members_open.update(|open| *open = !*open);
                    })
                })
            },
        ))
        .into_any()
}

/// A row and what depends on the row before it.
#[derive(Clone)]
struct Placed {
    row: Row,
    new_day: bool,
    first: bool,
}

fn place(rows: &[Row]) -> Vec<Placed> {
    let mut previous: Option<(i64, (UserId, Option<String>), bool)> = None;
    rows.iter()
        .map(|row| {
            let (author, system) = row.message.with_untracked(|m| {
                // A bridge gives several names to one account.
                let who = (m.author.clone(), m.masquerade_name.clone());
                (who, m.system.is_some())
            });
            let new_day = previous
                .as_ref()
                .is_none_or(|(at, ..)| day(*at) != day(row.at));
            let first = new_day
                || previous.as_ref().is_none_or(|(at, who, was_system)| {
                    *who != author || *was_system || system || row.at - at > GROUP_MS
                });
            previous = Some((row.at, author, system));
            Placed {
                row: row.clone(),
                new_day,
                first,
            }
        })
        .collect()
}

fn day(at: TimestampMs) -> (u32, u32, u32) {
    let date = js_sys::Date::new(&(at as f64).into());
    (date.get_full_year(), date.get_month(), date.get_date())
}

fn top_in(list: &web_sys::Element, row: &web_sys::Element) -> f64 {
    row.get_bounding_client_rect().top() - list.get_bounding_client_rect().top()
}

/// The first message in view, and its distance from the top of the list.
fn first_visible(list: &web_sys::Element) -> Option<(String, f64)> {
    let rows = list.children();
    (0..rows.length())
        .filter_map(|index| rows.item(index))
        .filter(|row| row.id().starts_with("m-"))
        .map(|row| (row.id(), top_in(list, &row), row.client_height()))
        .find(|(_, top, height)| top + f64::from(*height) > 0.0)
        .map(|(id, top, _)| (id, top))
}

fn timeline(id: ChannelId) -> AnyView {
    let ui = ui();
    let list = NodeRef::<Div>::new();
    // `true` while the end of the conversation is in view.
    let at_end = StoredValue::new(true);
    let place_kept = StoredValue::new(None::<(String, f64)>);
    let changing = StoredValue::new(false);
    let last_top = StoredValue::new(0);

    // Keep the place of the reader when rows change. The height of the list is
    // not sufficient: rows can leave one end while others arrive at the other.
    Effect::new(move |_| {
        ui.rows.with(|_| ());
        ui.layout.get();
        let Some(element) = list.get() else { return };
        changing.set_value(true);
        request_animation_frame(move || {
            if at_end.try_get_value().unwrap_or(false) {
                element.set_scroll_top(element.scroll_height());
            } else if let Some((id, old_top)) = place_kept.try_get_value().flatten()
                && let Some(row) = document().get_element_by_id(&id)
            {
                let moved = top_in(&element, &row) - old_top;
                element.set_scroll_top(element.scroll_top() + moved.round() as i32);
            }
            place_kept.try_set_value(first_visible(&element));
            last_top.try_set_value(element.scroll_top());
            changing.try_set_value(false);
        });
    });

    let (older, newer, recent) = (id.clone(), id.clone(), id);
    let load_older = move || {
        let first = ui
            .rows
            .with_untracked(|rows| rows.first().map(|r| r.id.clone()));
        if ui.has_older.get_untracked()
            && !ui.loading.get_untracked()
            && let Some(first) = first
        {
            ui.fetch(older.clone(), PageAnchor::Before(first));
        }
    };
    let load_newer = move || {
        let last = ui
            .rows
            .with_untracked(|rows| rows.last().map(|r| r.id.clone()));
        if ui.has_newer.get_untracked()
            && !ui.loading.get_untracked()
            && let Some(last) = last
        {
            ui.fetch(newer.clone(), PageAnchor::After(last));
        }
    };
    let older_click = load_older.clone();
    div()
        .class("timeline")
        .id("messages")
        .tabindex("0")
        .role("log")
        .aria_label(ui.t(|t| t.messages))
        .aria_busy(move || ui.loading.get().to_string())
        .node_ref(list)
        .on(ev::scroll, move |_| {
            const NEAR: i32 = 200;
            let Some(element) = list.get_untracked() else {
                return;
            };
            let below = element.scroll_height() - element.scroll_top() - element.client_height();
            // Only the reader leaves the end, by going up. A picture that grows
            // under the view does not, and neither do old rows that go away: they
            // move the view up while many messages arrive.
            let top = element.scroll_top();
            let is_kept = changing.get_value() || top >= last_top.get_value();
            let follows = at_end.get_value() && is_kept;
            last_top.set_value(top);
            at_end.set_value((below < 40 || follows) && !ui.has_newer.get_untracked());
            if !changing.get_value() {
                place_kept.set_value(first_visible(&element));
            }
            if top < NEAR && !at_end.get_value() {
                load_older();
            }
            if below < NEAR {
                load_newer();
            }
        })
        .child((
            move || {
                ui.has_older.get().then(|| {
                    let load = older_click.clone();
                    text_button(Tone::Plain, ui.t(|t| t.older), load)
                })
            },
            move || {
                let empty = ui.rows.with(Vec::is_empty);
                (empty && ui.loading.get())
                    .then(|| p().class("hint pad").child(ui.t(|t| t.loading)))
            },
            move || {
                let empty = ui.rows.with(Vec::is_empty);
                (empty && !ui.loading.get())
                    .then(|| p().class("hint pad").child(ui.t(|t| t.empty_channel)))
            },
            For(ForProps::builder()
                .each(move || ui.rows.with(|rows| place(rows)))
                .key(|p| (p.row.serial, p.new_day, p.first))
                .children(message_row)
                .build()),
            move || {
                let id = recent.clone();
                ui.has_newer.get().then(|| {
                    div().class("to-recent").child(text_button(
                        Tone::Primary,
                        ui.t(|t| t.newer),
                        move || {
                            at_end.set_value(true);
                            ui.load(id.clone(), PageAnchor::Latest);
                        },
                    ))
                })
            },
        ))
        .into_any()
}

fn message_row(placed: Placed) -> AnyView {
    let ui = ui();
    let message = placed.row.message;
    let at = placed.row.at;
    let (id, author) = message.with_untracked(|m| (m.id.clone(), m.author.clone()));
    let body = message.clone();
    let is_mention = {
        let message = message.clone();
        Memo::new(move |_| message.with(|m| m.mentions.iter().any(|u| ui.is_me(u))))
    };
    let notice = {
        let message = message.clone();
        Memo::new(move |_| message.with(|m| m.system.clone()))
    };
    let first = placed.first;
    let mine = ui.is_me(&author);
    let chosen = Memo::new({
        let id = id.clone();
        move |_| ui.chosen.with(|all| all.contains(&id))
    });
    let choosing = Memo::new(move |_| ui.chosen.with(|all| !all.is_empty()));
    let (pick, picked) = (id.clone(), message.clone());
    let check_box = move || {
        let may = choosing.get() && picked.with_untracked(|m| can_choose(ui, m));
        let id = pick.clone();
        may.then(|| {
            input()
                .r#type("checkbox")
                .class("choose")
                .aria_label(ui.t(|t| t.select))
                .prop("checked", move || chosen.get())
                .on(ev::change, move |_| choose(ui, &id))
        })
    };
    (
        placed.new_day.then(|| {
            div()
                .class("day")
                .role("separator")
                .child(span().child(move || date_only(ui, at)))
        }),
        article()
            .class(if first { "message first" } else { "message" })
            .class(("mine", mine))
            .class(("mentioned", move || is_mention.get()))
            .class(("chosen", move || chosen.get()))
            .id(format!("m-{id}"))
            .tabindex("-1")
            .child((check_box, move || match notice.get() {
                Some(notice) => system_line(ui, &notice, at),
                None => (
                    div().class("gutter").child(if first {
                        Either::Left(author_avatar(ui, author.clone()))
                    } else {
                        Either::Right(span().class("hover-time").child(time_only(at)))
                    }),
                    live_body(ui, body.clone(), first),
                    {
                        let body = body.clone();
                        move || body.with(|m| message_actions(ui, m))
                    },
                )
                    .into_any(),
            })),
    )
        .into_any()
}

/// Body of a message in the timeline. A reaction or a progress must not load
/// its media again, nor stop a video, so each part follows its own data.
fn live_body(ui: Ui, message: ArcRwSignal<MessageView>, first: bool) -> AnyView {
    let head = Memo::new({
        let message = message.clone();
        move |_| {
            message.with(|m| MessageView {
                reactions: Vec::new(),
                delivery: Delivery::Sent,
                ..m.clone()
            })
        }
    });
    let readable =
        Memo::new(move |_| head.with(|m| !matches!(m.protection, Protection::Undecryptable(_))));
    let files = Memo::new(move |_| head.with(|m| m.attachments.clone()));
    div()
        .class("message-main")
        .child((
            move || first.then(|| head.with(|m| message_head(ui, m))),
            move || {
                if !readable.get() {
                    return head.with(|m| message_body(ui, m));
                }
                let message = message.clone();
                (
                    move || head.with(|m| body_top(ui, m)),
                    move || files.with(|all| attachments(ui, all)),
                    move || message.with(|m| body_end(ui, m)),
                )
                    .into_any()
            },
        ))
        .into_any()
}

fn author_avatar(ui: Ui, author: UserId) -> AnyView {
    let id = author.clone();
    button()
        .r#type("button")
        .class("avatar-button")
        // The name next to it opens the same dialog.
        .tabindex("-1")
        .aria_hidden("true")
        .on(ev::click, move |_| {
            ui.dialog.set(Some(Dialog::Profile(id.clone())));
        })
        .child(avatar(author, false))
        .into_any()
}

fn message_head(ui: Ui, m: &MessageView) -> AnyView {
    let id = m.author.clone();
    let bot = ui
        .users
        .with_untracked(|all| all.get(&m.author).is_some_and(|u| u.bot));
    div()
        .class("message-head")
        .child((
            button()
                .r#type("button")
                .class("author")
                .on(ev::click, move |_| {
                    ui.dialog.set(Some(Dialog::Profile(id.clone())));
                })
                .child(user_name(m.author.clone(), ui.server.get_untracked())),
            bot.then(|| span().class("tag").child(ui.t(|t| t.bot))),
            m.masquerade_name.as_ref().map(|name| {
                span()
                    .class("tag")
                    .child((name_view(name), " · ", ui.t(|t| t.webhook)))
            }),
            time().class("hint").child(date_time(ui, m.created_at)),
            m.pinned.then(|| {
                span()
                    .class("hint")
                    .role("img")
                    .aria_label(ui.t(|t| t.pinned))
                    .child(icon(Icon::Pin))
            }),
        ))
        .into_any()
}

fn unreadable_text(ui: Ui, reason: UndecryptableReason) -> &'static str {
    let t = ui.texts();
    match reason {
        UndecryptableReason::NoSession => t.unreadable_no_session,
        UndecryptableReason::Damaged => t.unreadable_damaged,
        UndecryptableReason::WrongContext => t.unreadable_context,
        UndecryptableReason::NotForThisDevice => t.unreadable_device,
        UndecryptableReason::UnsupportedVersion => t.unreadable_version,
    }
}

pub fn message_body(ui: Ui, m: &MessageView) -> AnyView {
    if let Protection::Undecryptable(reason) = m.protection {
        let channel = m.channel.clone();
        let renew = matches!(
            reason,
            UndecryptableReason::NoSession | UndecryptableReason::Damaged
        );
        return div()
            .class("note warn")
            .child((
                p().child(move || unreadable_text(ui, reason)),
                renew.then(|| {
                    text_button(Tone::Plain, ui.t(|t| t.renew_session), move || {
                        ui.act(Command::RenewSession {
                            channel: channel.clone(),
                        });
                    })
                }),
            ))
            .into_any();
    }
    (
        body_top(ui, m),
        attachments(ui, &m.attachments),
        body_end(ui, m),
    )
        .into_any()
}

/// The instance must learn nothing about the content of this message.
fn is_private(m: &MessageView) -> bool {
    m.protection != Protection::Clear
}

fn body_top(ui: Ui, m: &MessageView) -> AnyView {
    (
        (m.protection == Protection::ClearInEncrypted).then(|| {
            p().class("note bad")
                .role("alert")
                .child((icon(Icon::Warning), ui.t(|t| t.alert_clear)))
        }),
        m.replies
            .iter()
            .map(|id| quoted(ui, id.clone(), m.channel.clone()))
            .collect_view(),
        (!m.content.is_empty()).then(|| {
            div()
                .class("text")
                .child(rich_text(&m.content, is_private(m)))
        }),
        m.edited_at
            .is_some()
            .then(|| span().class("hint edited").child(ui.t(|t| t.edited))),
    )
        .into_any()
}

fn attachments(ui: Ui, all: &[AttachmentView]) -> AnyView {
    all.iter()
        .map(|a| attachment(ui, a.clone()))
        .collect_view()
        .into_any()
}

fn body_end(ui: Ui, m: &MessageView) -> AnyView {
    let server = ui.server.get_untracked();
    (
        m.embeds.iter().map(|e| embed(ui, e)).collect_view(),
        reactions(ui, m, server),
        delivery(ui, m),
    )
        .into_any()
}

fn quoted(ui: Ui, id: MessageId, channel: ChannelId) -> AnyView {
    let target = id.clone();
    let message = Memo::new(move |_| ui.find_message(&id));
    button()
        .r#type("button")
        .class("quoted")
        .on(ev::click, move |_| jump(ui, &channel, &target))
        .child((icon(Icon::Reply), move || match message.get() {
            Some(m) => Either::Left((
                strong().child(ui.name(&m.author)),
                span().class("ellipsis").child(match m.attachments.first() {
                    Some(file) if m.content.is_empty() => safe_name(&file.name).text,
                    _ => summary(&m.content),
                }),
            )),
            None => Either::Right(span().child(ui.t(|t| t.quoted_missing))),
        }))
        .into_any()
}

/// Shows a message, and loads the page around it if needed.
pub fn jump(ui: Ui, channel: &ChannelId, id: &MessageId) {
    let element = format!("m-{id}");
    if ui.is_open(channel) && crate::dialogs::focus_by_id(&element) {
        return;
    }
    ui.open_at(channel.clone(), PageAnchor::Around(id.clone()));
    ui.spawn(async move {
        for _ in 0..40 {
            gloo_timers::future::TimeoutFuture::new(100).await;
            if crate::dialogs::focus_by_id(&element) {
                return;
            }
        }
    });
}

fn attachment(ui: Ui, a: AttachmentView) -> AnyView {
    let url = RwSignal::new(None::<Arc<BlobUrl>>);
    let failed = RwSignal::new(false);
    let small = a.kind == MediaKind::Image && a.size < 5_000_000;
    let media = a.media.clone();
    let load = move |then: fn(&BlobUrl, &str), name: String| {
        let media = media.clone();
        ui.spawn(async move {
            match api::media(ui, &media).await {
                Ok(blob) => {
                    then(&blob, &name);
                    url.try_set(Some(Arc::new(blob)));
                }
                Err(error) => {
                    failed.try_set(true);
                    ui.fail(&error);
                }
            }
        });
    };
    if small {
        load(|_, _| {}, String::new());
    }
    let (show, save) = (load.clone(), load);
    let name = safe_name(&a.name).text;
    let (alt, file) = (name.clone(), a.name.clone());
    let kind = a.kind;
    let size = a.size;
    figure()
        .class("attachment")
        .child((
            move || {
                let shown = url.get()?;
                let source = shown.as_str().to_owned();
                match kind {
                    MediaKind::Image => Some(
                        img()
                            .src(source)
                            .alt(alt.clone())
                            .on(ev::load, move |_| {
                                ui.layout.update(|n| *n = n.wrapping_add(1))
                            })
                            .into_any(),
                    ),
                    MediaKind::Audio => Some(audio().controls(true).src(source).into_any()),
                    MediaKind::Video => Some(video().controls(true).src(source).into_any()),
                    MediaKind::File => None,
                }
            },
            figcaption().child((
                icon(Icon::File),
                name_view(&a.name),
                span()
                    .class("hint")
                    .child(move || file_size(size, ui.french())),
                a.encrypted.then(|| {
                    span()
                        .class("tag")
                        .child((icon(Icon::Lock), ui.t(|t| t.file_encrypted)))
                }),
                move || {
                    let show = show.clone();
                    let needed = kind != MediaKind::File
                        && url.with(Option::is_none)
                        && (!small || failed.get());
                    needed.then(|| {
                        text_button(Tone::Plain, ui.t(|t| t.show_media), move || {
                            show(|_, _| {}, String::new());
                        })
                    })
                },
                text_button(Tone::Plain, ui.t(|t| t.download), move || {
                    match url.get_untracked() {
                        Some(blob) => save_file(blob.as_str(), &file),
                        None => save(|blob, name| save_file(blob.as_str(), name), file.clone()),
                    }
                }),
            )),
        ))
        .into_any()
}

fn embed(ui: Ui, e: &EmbedView) -> AnyView {
    let title = e.title.clone().or_else(|| e.url.clone());
    let url = e.url.as_deref().and_then(SafeUrl::new);
    aside()
        .class("embed")
        .child((
            e.site
                .as_ref()
                .map(|site| p().class("hint").child(name_view(site))),
            title.map(|title| match url {
                Some(url) => link(ui, &url, safe_name(&title).text),
                None => strong().child(safe_name(&title).text).into_any(),
            }),
            e.description
                .as_ref()
                .map(|text| p().dir("auto").child(summary(text))),
        ))
        .into_any()
}

pub fn react(ui: Ui, message: &MessageId, channel: &ChannelId, emoji: ReactionEmoji, on: bool) {
    ui.act(Command::SetReaction {
        message: message.clone(),
        emoji,
        on,
        expected_privacy: ui.seen_privacy(channel),
    });
}

fn reactions(ui: Ui, m: &MessageView, server: Option<ServerId>) -> AnyView {
    if m.reactions.is_empty() {
        return ().into_any();
    }
    let list = m
        .reactions
        .iter()
        .map(|reaction| {
            let mine = reaction.users.iter().any(|u| untrack(|| ui.is_me(u)));
            let names: Vec<_> = reaction
                .users
                .iter()
                .take(20)
                .map(|u| plain_name(&untrack(|| ui.name_in(u, server.as_ref()))))
                .collect();
            let (id, channel, emoji) = (m.id.clone(), m.channel.clone(), reaction.emoji.clone());
            button()
                .r#type("button")
                .class("reaction")
                .class(("mine", mine))
                .aria_pressed(mine.to_string())
                .title(names.join(", "))
                .on(ev::click, move |_| {
                    react(ui, &id, &channel, emoji.clone(), !mine);
                })
                .child((
                    match &reaction.emoji {
                        ReactionEmoji::Unicode(text) => safe_name(text).text.into_any(),
                        ReactionEmoji::Custom(id) => custom_emoji(ui, id.clone(), is_private(m)),
                    },
                    span().child(reaction.users.len()),
                ))
        })
        .collect_view();
    div().class("reactions").child(list).into_any()
}

fn delivery(ui: Ui, m: &MessageView) -> AnyView {
    let id = m.id.clone();
    let channel = m.channel.clone();
    let clear = m.protection == Protection::Clear;
    let discard = {
        let id = id.clone();
        move || {
            // An event removes the message, or shows it again without its change.
            ui.act(Command::DiscardMessage {
                message: id.clone(),
            });
        }
    };
    match m.delivery.clone() {
        Delivery::Sent => ().into_any(),
        Delivery::Queued => p()
            .class("delivery")
            .child((
                ui.t(|t| t.state_queued),
                text_button(Tone::Plain, ui.t(|t| t.cancel), discard),
            ))
            .into_any(),
        Delivery::Sending {
            sent_bytes,
            total_bytes,
        } => {
            let percent = (sent_bytes * 100).checked_div(total_bytes).unwrap_or(0);
            p().class("delivery")
                .child((
                    progress().max("100").value(percent.to_string()),
                    move || fill(ui.texts().state_sending, percent),
                    text_button(Tone::Plain, ui.t(|t| t.cancel), discard),
                ))
                .into_any()
        }
        Delivery::Failed { error, can_retry } => p()
            .class("delivery failed")
            .role("alert")
            .child((
                move || fill(ui.texts().state_failed, error_text(ui.texts(), error)),
                move || {
                    // A clear message stays here if the conversation is encrypted
                    // now. The user can copy it into a new message.
                    let now = ui
                        .channel(&channel)
                        .map_or(Privacy::Clear, |c| c.security.state.next_message());
                    let (id, channel) = (id.clone(), channel.clone());
                    (can_retry && !(clear && now == Privacy::Encrypted)).then(|| {
                        text_button(Tone::Primary, ui.t(|t| t.retry), move || {
                            ui.act(Command::RetryMessage {
                                message: id.clone(),
                                expected_privacy: ui.seen_privacy(&channel),
                            });
                        })
                    })
                },
                text_button(Tone::Plain, ui.t(|t| t.not_send), discard),
            ))
            .into_any(),
    }
}

fn message_actions(ui: Ui, m: &MessageView) -> AnyView {
    if m.delivery != Delivery::Sent {
        return ().into_any();
    }
    let mine = untrack(|| ui.is_me(&m.author));
    let abilities = ui
        .channels
        .with_untracked(|all| all.get(&m.channel).map(|c| c.abilities))
        .unwrap_or_default();
    let readable = !matches!(m.protection, Protection::Undecryptable(_));
    let channel = m.channel.clone();
    let id = m.id.clone();
    let update = {
        let channel = channel.clone();
        move |change: &dyn Fn(&mut Draft)| {
            ui.edit_draft(&channel, |draft| change(draft));
            crate::dialogs::focus_by_id("composer");
        }
    };
    let (reply_to, reply_update) = (id.clone(), update.clone());
    let edited = m.clone();
    let (react_id, pin_id, delete_id, report_id) = (id.clone(), id.clone(), id.clone(), id.clone());
    let (choose_id, clear_id) = (id.clone(), id.clone());
    let copied = m.content.clone();
    let pinned = m.pinned;
    div()
        .class("message-actions")
        .role("group")
        .aria_label(ui.t(|t| t.more))
        .child((
            (abilities.react && readable).then(|| {
                icon_button(Icon::Smile, ui.t(|t| t.react), move || {
                    ui.dialog.set(Some(Dialog::React(react_id.clone())));
                })
            }),
            (abilities.send && readable).then(|| {
                icon_button(Icon::Reply, ui.t(|t| t.reply), move || {
                    reply_update(&|draft| {
                        if draft.editing.is_some() {
                            draft.stop_context();
                        }
                        draft.reply = Some(reply_to.clone());
                    });
                })
            }),
            (mine && readable).then(|| {
                icon_button(Icon::Edit, ui.t(|t| t.edit), move || {
                    update(&|draft| draft.start_edit(&edited));
                })
            }),
            (!m.content.is_empty()).then(|| {
                icon_button(Icon::Copy, ui.t(|t| t.copy_text), move || {
                    copy(ui, &copied);
                })
            }),
            abilities.manage_messages.then(|| {
                icon_button(
                    Icon::Pin,
                    move || {
                        let t = ui.texts();
                        if pinned { t.unpin } else { t.pin }
                    },
                    move || {
                        ui.act(Command::SetPinned {
                            message: pin_id.clone(),
                            pinned: !pinned,
                        });
                    },
                )
            }),
            (!mine && ui.has(Feature::Reports)).then(|| {
                icon_button(Icon::Flag, ui.t(|t| t.report), move || {
                    ui.dialog.set(Some(Dialog::Report(report_id.clone())));
                })
            }),
            (abilities.manage_messages && !m.reactions.is_empty() && !is_private(m)).then(|| {
                icon_button(Icon::Clear, ui.t(|t| t.clear_reactions), move || {
                    let command = Command::ClearReactions {
                        message: clear_id.clone(),
                    };
                    ui.confirm(ui.texts().clear_reactions_confirm, command);
                })
            }),
            can_choose(ui, m).then(|| {
                icon_button(Icon::Select, ui.t(|t| t.select), move || {
                    choose(ui, &choose_id);
                })
            }),
            (mine || abilities.manage_messages).then(|| {
                icon_button(Icon::Trash, ui.t(|t| t.delete), move || {
                    let command = Command::DeleteMessage {
                        message: delete_id.clone(),
                    };
                    ui.confirm(ui.texts().delete_message_confirm, command);
                })
            }),
        ))
        .into_any()
}

fn system_line(ui: Ui, notice: &SystemNotice, at: TimestampMs) -> AnyView {
    let t = ui.texts();
    let who = |template: &str, id: &UserId| fill(template, ui.name(id));
    let text = match notice {
        SystemNotice::MemberAdded { user, .. } => who(t.sys_added, user),
        SystemNotice::MemberRemoved { user, .. } => who(t.sys_removed, user),
        SystemNotice::MemberJoined { user } => who(t.sys_joined, user),
        SystemNotice::MemberLeft { user } => who(t.sys_left, user),
        SystemNotice::MemberKicked { user } => who(t.sys_kicked, user),
        SystemNotice::MemberBanned { user } => who(t.sys_banned, user),
        SystemNotice::ChannelRenamed { name, .. } => fill(t.sys_renamed, plain_name(name)),
        SystemNotice::ChannelDescriptionChanged { by } => who(t.sys_description, by),
        SystemNotice::ChannelIconChanged { by } => who(t.sys_icon, by),
        SystemNotice::OwnerChanged { to, .. } => who(t.sys_owner, to),
        SystemNotice::MessagePinned { by } => who(t.sys_pinned, by),
        SystemNotice::MessageUnpinned { by } => who(t.sys_unpinned, by),
        SystemNotice::EncryptionOffered { by } => who(t.sys_offered, by),
        SystemNotice::EncryptionStarted => t.sys_started.to_owned(),
        SystemNotice::EncryptionEnded => t.sys_ended.to_owned(),
        SystemNotice::KeyChanged { user } => who(t.sys_key, user),
        SystemNotice::TimerChanged { by, .. } => who(t.sys_timer, by),
        SystemNotice::Unknown => t.sys_unknown.to_owned(),
        // The instance writes this one. It must not look like our own notices.
        SystemNotice::Text(text) => fill(t.sys_from_instance, plain_name(text)),
    };
    p().class("system")
        .child((
            span().child(text),
            time().class("hint").child(time_only(at)),
        ))
        .into_any()
}

fn typing_line(id: ChannelId) -> AnyView {
    let ui = ui();
    p().class("typing hint")
        .role("status")
        .child(move || {
            let who: Vec<_> = ui.typing.with(|all| {
                all.keys()
                    .filter(|(channel, user)| *channel == id && !ui.is_me(user))
                    .map(|(_, user)| user.clone())
                    .collect()
            });
            match who.as_slice() {
                [] => String::new(),
                [one] => fill(ui.texts().typing_one, ui.name(one)),
                _ => ui.texts().typing_many.to_owned(),
            }
        })
        .into_any()
}

fn member_list(view: Memo<Option<ChannelView>>) -> AnyView {
    let ui = ui();
    let server = Memo::new(move |_| view.with(|c| c.as_ref().and_then(|c| c.server.clone())));
    Effect::new(move |_| {
        if let Some(server) = server.get() {
            load_members(ui, server);
        }
    });
    let list = Memo::new(move |_| {
        let ids: Vec<UserId> = match server.get() {
            Some(server) => ui.members.with(|all| {
                all.get(&server)
                    .map(|m| m.keys().cloned().collect())
                    .unwrap_or_default()
            }),
            None => view.with(|c| c.as_ref().map(|c| c.recipients.clone()).unwrap_or_default()),
        };
        let mut found: Vec<_> = ui.users.with(|all| {
            ids.into_iter()
                .map(|id| {
                    let offline = all.get(&id).is_none_or(|u| {
                        matches!(u.presence, Presence::Offline | Presence::Invisible)
                    });
                    (
                        offline,
                        ui.name_in(&id, server.get().as_ref()).to_lowercase(),
                        id,
                    )
                })
                .collect()
        });
        found.sort();
        found.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>()
    });
    aside()
        .class("members soft-glass")
        .aria_label(ui.t(|t| t.members))
        .child((
            h2().child(move || format!("{} ({})", ui.texts().members, list.with(Vec::len))),
            ul().child(For(ForProps::builder()
                // A very big server would make the page slow.
                .each(move || list.with(|l| l.iter().take(500).cloned().collect::<Vec<_>>()))
                .key(Clone::clone)
                .children(move |id| {
                    let open = id.clone();
                    let owner_id = id.clone();
                    let is_owner = Memo::new(move |_| {
                        let server_owner = server
                            .get()
                            .and_then(|s| ui.server_view(&s))
                            .map(|s| s.owner);
                        let owner = server_owner
                            .or_else(|| view.with(|c| c.as_ref().and_then(|c| c.owner.clone())));
                        owner.as_ref() == Some(&owner_id)
                    });
                    li().child(
                        button()
                            .r#type("button")
                            .class("channel")
                            .on(ev::click, move |_| {
                                ui.dialog.set(Some(match server.get_untracked() {
                                    Some(server) => Dialog::Member(server, open.clone()),
                                    None => Dialog::Profile(open.clone()),
                                }));
                            })
                            .child((
                                avatar(id.clone(), true),
                                span()
                                    .class("ellipsis")
                                    .child(user_name(id, server.get_untracked())),
                                move || {
                                    is_owner
                                        .get()
                                        .then(|| span().class("tag").child(ui.t(|t| t.owner)))
                                },
                            )),
                    )
                })
                .build())),
        ))
        .into_any()
}

/// Loads the members of a server once. Events keep the list up to date.
pub fn load_members(ui: Ui, server: ServerId) {
    if ui.members.with_untracked(|all| all.contains_key(&server)) {
        return;
    }
    let command = Command::FetchMembers {
        server: server.clone(),
    };
    ui.ask(command, move |reply| {
        if let Reply::Members(page) = reply {
            ui.learn(page.users);
            let members = page
                .members
                .into_iter()
                .map(|m| (m.user.clone(), m))
                .collect();
            ui.members.update(|all| drop(all.insert(server, members)));
        }
    });
}
