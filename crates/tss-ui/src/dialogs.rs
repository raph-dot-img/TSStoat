//! Dialogs. The native element keeps the focus inside and closes with Escape.
use crate::chat::{jump, message_body, react};
use crate::composer::emoji_grid;
use crate::i18n::fill;
use crate::markdown::SafeUrl;
use crate::rich::rich_text;
use crate::shell::open_direct;
use crate::state::{Dialog as Open, Ui, ui};
use crate::widgets::*;
use crate::{manage, security, settings};
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;
use wasm_bindgen::JsCast as _;

pub fn focus_by_id(id: &str) -> bool {
    let element = document()
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(element) = &element {
        element.scroll_into_view();
        let _ = element.focus();
    }
    element.is_some()
}

pub fn host() -> AnyView {
    let ui = ui();
    (move || ui.dialog.get().map(frame)).into_any()
}

fn frame(open: Open) -> AnyView {
    let ui = ui();
    let node = NodeRef::<Dialog>::new();
    let opener = document()
        .active_element()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        .map(send_wrapper::SendWrapper::new);
    on_cleanup(move || {
        // The browser gives the focus back only after Escape. This runs before
        // the dialog leaves the page, so the focus moves just after.
        leptos::task::spawn_local(async move {
            if let Some(opener) = opener
                && crate::state::focus_is_lost()
            {
                let _ = opener.focus();
            }
        });
    });
    Effect::new(move |_| {
        if let Some(element) = node.get() {
            // Fails only if the dialog is already open.
            let _ = element.show_modal();
        }
    });
    let wide = matches!(
        open,
        Open::Settings | Open::ServerSettings(_) | Open::Search | Open::Pinned(_)
    );
    let content = match open {
        Open::Settings => settings::dialog(),
        Open::Profile(user) => profile(user),
        Open::Safety(user) => security::safety_dialog(user),
        Open::Link(url) => external_link(url),
        Open::NewGroup => new_group(),
        Open::AddToGroup(channel) => add_to_group(channel),
        Open::AddServer => add_server(),
        Open::ServerSettings(server) => manage::server_dialog(server),
        Open::ChannelSettings(channel) => manage::channel_dialog(channel),
        Open::NewChannel(server) => manage::new_channel(server),
        Open::Member(server, user) => manage::member_dialog(server, user),
        Open::Pinned(channel) => pinned(channel),
        Open::Search => search(),
        Open::Report(message) => report(message),
        Open::Timer(channel) => security::timer_dialog(channel),
        Open::React(message) => reaction_picker(message),
        Open::Confirm { text, command } => confirm(text, command.0),
    };
    dialog()
        .class(if wide { "dialog wide" } else { "dialog" })
        .node_ref(node)
        .on(ev::close, move |_| ui.dialog.set(None))
        .child((
            div().class("dialog-close").child(icon_button(
                Icon::Close,
                ui.t(|t| t.close),
                move || ui.dialog.set(None),
            )),
            div().class("dialog-body").child(content),
            crate::shell::toasts(),
        ))
        .into_any()
}

fn confirm(text: String, command: Command) -> AnyView {
    let ui = ui();
    (
        p().child(text),
        div().class("row").child((
            // The harmless choice comes first and gets the focus.
            text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
                ui.dialog.set(None);
            }),
            text_button(Tone::Danger, ui.t(|t| t.confirm), move || {
                ui.act(command.clone());
                ui.dialog.set(None);
            }),
        )),
    )
        .into_any()
}

/// The browser rewrites the address in its real form: a look-alike letter in a
/// host name then shows as `xn--`.
fn external_link(raw: String) -> AnyView {
    let ui = ui();
    let real = web_sys::Url::new(&raw).ok().map(|url| url.href());
    let Some(url) = real.as_deref().and_then(SafeUrl::new) else {
        return p()
            .role("alert")
            .child(ui.t(|t| t.err_bad_request))
            .into_any();
    };
    let href = url.as_str().to_owned();
    (
        h2().child(ui.t(|t| t.link_title)),
        p().child(ui.t(|t| t.link_body)),
        p().class("address").dir("ltr").child(href.clone()),
        ui.has_proxy()
            .then(|| p().class("notice").child(ui.t(|t| t.link_outside_proxy))),
        div().class("row").child((
            text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
                ui.dialog.set(None);
            }),
            a().class("button primary")
                .href(href)
                .target("_blank")
                .rel("noopener noreferrer")
                .on(ev::click, move |_| ui.dialog.set(None))
                .child(ui.t(|t| t.link_open)),
        )),
    )
        .into_any()
}

fn profile(user: UserId) -> AnyView {
    let ui = ui();
    let view = RwSignal::new(None::<ProfileView>);
    ui.ask(Command::FetchProfile { user: user.clone() }, move |reply| {
        if let Reply::Profile(profile) = reply {
            ui.learn(vec![profile.user.clone()]);
            view.try_set(Some(*profile));
        }
    });
    let person = Memo::new({
        let user = user.clone();
        move |_| ui.user(&user)
    });
    let actions = user.clone();
    (
        div().class("profile-head").child((
            avatar(user.clone(), true),
            div().child((h2().child(user_name(user, None)), move || {
                person.get().map(|u| {
                    (
                        p().class("hint").child((
                            name_view(&u.username),
                            format!("#{}", u.discriminator),
                            " · ",
                            presence_text(ui, u.presence),
                        )),
                        u.status_text
                            .map(|text| p().child(crate::text::safe_name(&text).text)),
                    )
                })
            })),
        )),
        move || {
            view.get().map(|p| {
                let names = |ids: &[UserId]| {
                    ids.iter()
                        .map(|id| ui.name(id))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let servers = p
                    .mutual_servers
                    .iter()
                    .filter_map(|id| ui.server_view(id))
                    .map(|s| crate::text::plain_name(&s.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                let friends = names(&p.mutual_friends);
                (
                    p.trust.map(|trust| {
                        p_line(ui.t(|t| t.safety_number), security::trust_text(ui, trust))
                    }),
                    p.bio.filter(|b| !b.is_empty()).map(|bio| {
                        section().child((h3().child(ui.t(|t| t.bio)), rich_text(&bio, false)))
                    }),
                    (!friends.is_empty()).then(|| p_line(ui.t(|t| t.mutual_friends), friends)),
                    (!servers.is_empty()).then(|| p_line(ui.t(|t| t.mutual_servers), servers)),
                )
            })
        },
        move || {
            let relationship = person.with(|u| u.as_ref().map(|u| u.relationship));
            relationship.map(|r| relation_buttons(ui, &actions, r))
        },
    )
        .into_any()
}

fn p_line(
    label: impl Fn() -> &'static str + Send + Sync + 'static,
    value: impl Into<String>,
) -> AnyView {
    leptos::html::p()
        .child((strong().child(label), " : ", value.into()))
        .into_any()
}

fn relation_buttons(ui: Ui, user: &UserId, relationship: Relationship) -> AnyView {
    let friend = |tone, label: fn(&'static crate::i18n::Texts) -> &'static str, action| {
        let user = user.clone();
        text_button(tone, ui.t(label), move || {
            ui.act(Command::Friend {
                user: user.clone(),
                action,
            });
        })
        .into_any()
    };
    let ask_first = |label: fn(&'static crate::i18n::Texts) -> &'static str,
                     question: fn(&'static crate::i18n::Texts) -> &'static str,
                     action| {
        let user = user.clone();
        text_button(Tone::Danger, ui.t(label), move || {
            let command = Command::Friend {
                user: user.clone(),
                action,
            };
            ui.confirm(question(ui.texts()), command);
        })
        .into_any()
    };
    let write = {
        let user = user.clone();
        text_button(Tone::Primary, ui.t(|t| t.send_message), move || {
            open_direct(ui, user.clone());
        })
        .into_any()
    };
    let block = || ask_first(|t| t.block, |t| t.block_confirm, FriendAction::Block);
    let buttons = match relationship {
        Relationship::Me => vec![],
        Relationship::Friend => vec![
            write,
            ask_first(
                |t| t.friend_remove,
                |t| t.friend_remove_confirm,
                FriendAction::Remove,
            ),
            block(),
        ],
        Relationship::Incoming => vec![
            friend(Tone::Primary, |t| t.accept, FriendAction::Add),
            friend(Tone::Plain, |t| t.refuse, FriendAction::Remove),
            block(),
        ],
        Relationship::Outgoing => vec![
            friend(Tone::Plain, |t| t.cancel, FriendAction::Remove),
            block(),
        ],
        Relationship::Blocked => {
            vec![friend(Tone::Plain, |t| t.unblock, FriendAction::Unblock)]
        }
        Relationship::None => vec![
            write,
            friend(Tone::Plain, |t| t.friend_add, FriendAction::Add),
            block(),
        ],
        Relationship::BlockedByOther => vec![block()],
    };
    div().class("row").child(buttons).into_any()
}

/// List of friends with check boxes.
fn friend_choice(ui: Ui, chosen: RwSignal<Vec<UserId>>, except: Vec<UserId>) -> AnyView {
    let mut friends = ui.users.with_untracked(|all| {
        all.values()
            .filter(|u| u.relationship == Relationship::Friend && !except.contains(&u.id))
            .map(|u| (u.shown_name().to_lowercase(), u.id.clone()))
            .collect::<Vec<_>>()
    });
    friends.sort();
    let empty = friends.is_empty();
    fieldset()
        .class("choices")
        .child((
            legend().child(ui.t(|t| t.friends)),
            empty.then(|| p().class("hint").child(ui.t(|t| t.none))),
            friends
                .into_iter()
                .map(|(_, id)| {
                    let (this, shown) = (id.clone(), id.clone());
                    label().class("toggle").child((
                        input()
                            .r#type("checkbox")
                            .prop("checked", move || chosen.with(|all| all.contains(&this)))
                            .on(ev::change, move |e| {
                                let on = event_target_checked(&e);
                                chosen.update(|all| {
                                    all.retain(|u| *u != id);
                                    if on {
                                        all.push(id.clone());
                                    }
                                });
                            }),
                        avatar(shown.clone(), false),
                        user_name(shown, None),
                    ))
                })
                .collect_view(),
        ))
        .into_any()
}

fn new_group() -> AnyView {
    let ui = ui();
    let name = RwSignal::new(String::new());
    let chosen = RwSignal::new(Vec::new());
    let busy = RwSignal::new(false);
    (
        h2().child(ui.t(|t| t.new_group)),
        form_view(
            move || {
                if name.with_untracked(|n| n.trim().is_empty()) {
                    return;
                }
                let command = Command::CreateGroup {
                    name: name.get_untracked().trim().to_owned(),
                    members: chosen.get_untracked(),
                };
                ui.ask(command, move |reply| {
                    if let Reply::Channel(channel) = reply {
                        let id = channel.id.clone();
                        ui.channels
                            .update(|all| drop(all.insert(id.clone(), *channel)));
                        ui.dialog.set(None);
                        ui.open(id);
                    }
                });
            },
            (
                field(ui.t(|t| t.group_name), "text", name),
                friend_choice(ui, chosen, Vec::new()),
                submit(ui.t(|t| t.create), busy),
            ),
        ),
    )
        .into_any()
}

fn add_to_group(channel: ChannelId) -> AnyView {
    let ui = ui();
    let members = ui.channels.with_untracked(|all| {
        all.get(&channel)
            .map(|c| c.recipients.clone())
            .unwrap_or_default()
    });
    let chosen = RwSignal::new(Vec::new());
    (
        h2().child(ui.t(|t| t.group_add)),
        friend_choice(ui, chosen, members),
        text_button(Tone::Primary, ui.t(|t| t.add), move || {
            for user in chosen.get_untracked() {
                ui.act(Command::AddGroupMember {
                    channel: channel.clone(),
                    user,
                });
            }
            ui.dialog.set(None);
        }),
    )
        .into_any()
}

/// Accepts a code or a whole link, and keeps its last part.
fn invite_code(raw: &str) -> Option<InviteCode> {
    let last = raw.trim().trim_end_matches('/').rsplit('/').next()?;
    InviteCode::new(last)
}

fn add_server() -> AnyView {
    let ui = ui();
    let (code, name) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let invite = RwSignal::new(None::<InviteView>);
    let busy = RwSignal::new(false);
    (
        h2().child(ui.t(|t| t.join_server)),
        form_view(
            move || match invite_code(&code.get_untracked()) {
                Some(code) => ui.ask(Command::PreviewInvite { code }, move |reply| {
                    if let Reply::Invite(found) = reply {
                        invite.try_set(Some(found));
                    }
                }),
                None => ui.fail(&ErrorCode::NotFound.into()),
            },
            (
                field(ui.t(|t| t.invite_code), "text", code),
                submit(ui.t(|t| t.preview), busy),
            ),
        ),
        move || {
            invite.get().map(|found| {
                let code = found.code.clone();
                div().class("notice").child((
                    p().child((
                        ui.t(|t| t.invite_summary),
                        " ",
                        strong().child(name_view(&found.server_name)),
                        " · ",
                        name_view(&found.channel_name),
                    )),
                    found.member_count.map(|n| {
                        p().class("hint")
                            .child(move || fill(ui.texts().members_number, n))
                    }),
                    text_button(Tone::Primary, ui.t(|t| t.join), move || {
                        ui.ask(Command::JoinInvite { code: code.clone() }, move |_| {
                            ui.dialog.set(None);
                        });
                    }),
                ))
            })
        },
        hr(),
        h2().child(ui.t(|t| t.create_server)),
        form_view(
            move || {
                if name.with_untracked(|n| n.trim().is_empty()) {
                    return;
                }
                let command = Command::CreateServer {
                    name: name.get_untracked().trim().to_owned(),
                };
                ui.ask(command, move |_| ui.dialog.set(None));
            },
            (
                field(ui.t(|t| t.name), "text", name),
                submit(ui.t(|t| t.create), busy),
            ),
        ),
    )
        .into_any()
}

/// Found messages, each with a button that opens its place.
fn results(ui: Ui, page: MessagePage) -> AnyView {
    if page.messages.is_empty() {
        return p().class("hint").child(ui.t(|t| t.search_empty)).into_any();
    }
    ul().class("results")
        .child(
            page.messages
                .into_iter()
                .map(|m| {
                    let (channel, id) = (m.channel.clone(), m.id.clone());
                    let place = ui
                        .channel(&channel)
                        .map(|c| ui.channel_name(&c))
                        .unwrap_or_default();
                    li().child((
                        div().class("message-head").child((
                            strong().child(user_name(m.author.clone(), None)),
                            span()
                                .class("hint")
                                .child(format!("{place} · {}", date_time(ui, m.created_at))),
                            text_button(Tone::Plain, ui.t(|t| t.preview), move || {
                                ui.dialog.set(None);
                                jump(ui, &channel, &id);
                            }),
                        )),
                        message_body(ui, &m),
                    ))
                })
                .collect_view(),
        )
        .into_any()
}

fn pinned(channel: ChannelId) -> AnyView {
    let ui = ui();
    let page = RwSignal::new(None::<MessagePage>);
    ui.ask_for_dialog(Command::FetchPinned { channel }, page, move |reply| {
        let Reply::Messages(found) = reply else {
            return None;
        };
        ui.learn(found.users.clone());
        Some(found)
    });
    (h2().child(ui.t(|t| t.pinned)), move || match page.get() {
        Some(found) => results(ui, found),
        None => p().child(ui.t(|t| t.loading)).into_any(),
    })
        .into_any()
}

fn search() -> AnyView {
    let ui = ui();
    let query = RwSignal::new(String::new());
    let page = RwSignal::new(None::<MessagePage>);
    let busy = RwSignal::new(false);
    let show = move |reply| {
        if let Reply::Messages(found) = reply {
            ui.learn(found.users.clone());
            page.try_set(Some(found));
        }
    };
    let open = match ui.route.get_untracked() {
        crate::state::Route::Channel(id) => Some(id),
        crate::state::Route::Friends => None,
    };
    // The instance must not learn a word of an encrypted conversation.
    let remote = open.filter(|id| ui.seen_privacy(id) == Privacy::Clear);
    (
        h2().child(ui.t(|t| t.search)),
        p().class("hint").child(ui.t(|t| t.search_local)),
        form_view(
            move || {
                let command = Command::SearchLocal {
                    channel: None,
                    query: query.get_untracked(),
                };
                ui.ask(command, show);
            },
            (
                field(ui.t(|t| t.search), "text", query),
                div().class("row").child((
                    submit(ui.t(|t| t.search), busy),
                    remote.map(|channel| {
                        text_button(Tone::Plain, ui.t(|t| t.search_instance), move || {
                            let command = Command::SearchInstance {
                                channel: channel.clone(),
                                query: query.get_untracked(),
                            };
                            ui.ask(command, show);
                        })
                    }),
                )),
            ),
        ),
        move || page.get().map(|found| results(ui, found)),
    )
        .into_any()
}

fn reaction_picker(id: MessageId) -> AnyView {
    let ui = ui();
    let channel = untrack(|| ui.find_message(&id)).map(|m| m.channel);
    (
        h2().child(ui.t(|t| t.react)),
        channel.map(|channel| {
            emoji_grid(ui, move |emoji| {
                react(ui, &id, &channel, emoji, true);
                ui.dialog.set(None);
            })
        }),
    )
        .into_any()
}

/// The instance accepts 1,000 characters. The revealed text takes a part of them.
const REPORT_COMMENT_CLEAR: usize = 1_000;
const REPORT_COMMENT_ENCRYPTED: usize = 270;

fn report(message: MessageId) -> AnyView {
    let ui = ui();
    let preview = RwSignal::new(None::<ReportPreview>);
    let reason = RwSignal::new("NoneSpecified".to_owned());
    let comment = RwSignal::new(String::new());
    let command = Command::PrepareReport {
        message: message.clone(),
    };
    ui.ask_for_dialog(command, preview, |reply| match reply {
        Reply::Report(found) => Some(found),
        _ => None,
    });
    (h2().child(ui.t(|t| t.report_title)), move || {
        let Some(shown) = preview.get() else {
            return p().child(ui.t(|t| t.loading)).into_any();
        };
        let message = message.clone();
        let id = shown.preview.clone();
        let nothing = shown.revealed_text.is_none() && shown.revealed_files.is_empty();
        (
            p().child(move || {
                let t = ui.texts();
                if shown.encrypted {
                    t.report_encrypted
                } else {
                    t.report_clear
                }
            }),
            (shown.encrypted && nothing).then(|| p().child(ui.t(|t| t.report_nothing))),
            shown
                .revealed_text
                .map(|text| blockquote().dir("auto").child(text)),
            ul().child(
                shown
                    .revealed_files
                    .iter()
                    .map(|name| li().child(name_view(name)))
                    .collect_view(),
            ),
            shown
                .encrypted
                .then(|| p().child(ui.t(|t| t.report_neighbours))),
            choice(
                ui.t(|t| t.reason),
                move || {
                    let t = ui.texts();
                    [
                        ("NoneSpecified", t.reason_none),
                        ("Illegal", t.reason_illegal),
                        ("Malware", t.reason_malware),
                        ("Harassment", t.reason_harassment),
                        ("SpamAbuse", t.reason_spam),
                    ]
                    .map(|(key, text)| (key.to_owned(), text.to_owned()))
                    .into()
                },
                move || reason.get(),
                move |value| reason.set(value),
            ),
            short_text_area(
                ui.t(|t| t.report_comment),
                comment,
                if shown.encrypted {
                    REPORT_COMMENT_ENCRYPTED
                } else {
                    REPORT_COMMENT_CLEAR
                },
            ),
            text_button(Tone::Danger, ui.t(|t| t.report_send), move || {
                let command = Command::SubmitReport {
                    message: message.clone(),
                    preview: id.clone(),
                    reason: reason.get_untracked(),
                    comment: comment.get_untracked(),
                };
                ui.ask(command, move |_| {
                    ui.dialog.set(None);
                    ui.toast(ui.texts().report_done, false);
                });
            }),
        )
            .into_any()
    })
        .into_any()
}
