//! Frame of the program: servers, channels, conversation, members.
use crate::i18n::fill;
use crate::state::{Dialog, Link, Route, Ui, ui};
use crate::widgets::*;
use crate::{chat, dialogs, gate, security};
use leptos::either::Either;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use std::cmp::Reverse;
use tss_ipc::*;

pub fn app() -> AnyView {
    let ui = ui();
    let phase = Memo::new(move |_| ui.status.with(|s| s.as_ref().map(|s| s.phase)));
    let lost = Memo::new(move |_| ui.link.get() == Link::Lost);
    let no_dialog = Memo::new(move |_| ui.dialog.with(Option::is_none));
    let no_session = Memo::new(move |_| ui.link.get() == Link::NoSession);
    (
        move || {
            if no_session.get() {
                return gate::no_link();
            }
            match phase.get() {
                None => gate::no_link(),
                Some(Phase::NoVault) => gate::first_launch(),
                Some(Phase::Locked) => gate::locked(),
                Some(Phase::LoggedOut) => gate::logged_out(),
                Some(Phase::Ready) => ready(),
            }
        },
        move || {
            lost.get().then(|| {
                div()
                    .class("banner danger floating")
                    .role("alert")
                    .child(ui.t(|t| t.link_lost))
            })
        },
        dialogs::host(),
        move || no_dialog.get().then(toasts),
    )
        .into_any()
}

/// An open dialog shows them itself: it hides all that is outside.
pub fn toasts() -> AnyView {
    let ui = ui();
    let node = NodeRef::<Div>::new();
    // The glass of a dialog would keep them inside it, over its form. A popover
    // goes out. It opens again for each change, to be above a newer dialog.
    Effect::new(move |_| {
        let any = ui.toasts.with(|all| !all.is_empty());
        request_animation_frame(move || {
            if let Some(region) = node.try_get_untracked().flatten() {
                let _ = region.hide_popover();
                if any {
                    let _ = region.show_popover();
                }
            }
        });
    });
    div()
        .node_ref(node)
        .attr("popover", "manual")
        .class("toasts")
        .role("status")
        .aria_live("polite")
        .child(For(ForProps::builder()
            .each(move || ui.toasts.get())
            .key(|toast| toast.key)
            .children(move |toast| {
                let key = toast.key;
                div()
                    .class(if toast.error { "toast error" } else { "toast" })
                    .child((
                        span().child(toast.text),
                        icon_button(Icon::Close, ui.t(|t| t.close), move || {
                            ui.toasts.update(|all| all.retain(|t| t.key != key));
                        }),
                    ))
            })
            .build()))
        .into_any()
}

fn ready() -> AnyView {
    let ui = ui();
    div()
        .class("shell")
        .class(("nav-open", move || ui.nav_open.get()))
        .child((
            a().class("skip")
                .href("#messages")
                .on(ev::click, |e| {
                    e.prevent_default();
                    dialogs::focus_by_id("messages");
                })
                .child(ui.t(|t| t.skip_to_messages)),
            div()
                .class("nav soft-glass")
                .child((brand(), server_rail(), side_panel())),
            // On a small screen, a touch outside closes the panel.
            div()
                .class("nav-shade")
                .on(ev::click, move |_| ui.nav_open.set(false)),
            leptos::html::main().class("content").child((
                connection_banner(),
                policy_notice(),
                move || match ui.route.get() {
                    Route::Friends => friends(),
                    Route::Channel(id) => chat::conversation(id),
                },
            )),
        ))
        .into_any()
}

/// Name of the program, and the friends. They stay in view in a server too.
fn brand() -> AnyView {
    let ui = ui();
    let active = Memo::new(move |_| ui.route.get() == Route::Friends);
    let requests = Memo::new(move |_| {
        ui.users.with(|all| {
            all.values()
                .filter(|u| u.relationship == Relationship::Incoming)
                .count() as u32
        })
    });
    header()
        .class("brand")
        .child((
            span().class("brand-mark").aria_hidden("true"),
            strong().class("grow").child(APP_SHORT_NAME),
            button()
                .r#type("button")
                .class("icon-button friends")
                .class(("active", move || active.get()))
                .attr("aria-current", move || active.get().then_some("page"))
                .title(ui.t(|t| t.friends))
                .on(ev::click, move |_| {
                    ui.server.set(None);
                    ui.route.set(Route::Friends);
                    ui.nav_open.set(false);
                })
                .child((
                    icon(Icon::People),
                    span().class("visually-hidden").child(ui.t(|t| t.friends)),
                    // The bubble is hidden from screen readers.
                    move || {
                        let count = requests.get();
                        (count > 0)
                            .then(|| span().class("visually-hidden").child(format!("({count})")))
                    },
                    count_bubble(move || requests.get()),
                )),
        ))
        .into_any()
}

fn connection_banner() -> AnyView {
    let ui = ui();
    (move || {
        let text = match ui.connection.get() {
            Connection::Online => return None,
            Connection::Connecting => ui.texts().connecting.to_owned(),
            Connection::Offline { retry_in_ms } => {
                let mut text = fill(ui.texts().offline, retry_in_ms.div_ceil(1000));
                if ui.has_proxy() {
                    text.push(' ');
                    text.push_str(ui.texts().route_offline);
                }
                text
            }
        };
        Some(div().class("banner").role("status").child(text))
    })
    .into_any()
}

/// New terms of the instance. The user accepts them with a click (I9).
fn policy_notice() -> AnyView {
    let ui = ui();
    let changes = RwSignal::new(Vec::<PolicyChangeView>::new());
    Effect::new(move |_| {
        if ui.connection.get() == Connection::Online {
            ui.ask(Command::ListPolicyChanges, move |reply| {
                if let Reply::PolicyChanges(found) = reply {
                    changes.try_set(found);
                }
            });
        }
    });
    (move || {
        let found = changes.get();
        (!found.is_empty()).then(|| {
            div().class("notice").role("status").child((
                strong().child(ui.t(|t| t.policy_title)),
                ul().class("lines").child(
                    found
                        .into_iter()
                        .map(|change| {
                            li().child((
                                div().class("grow").child((
                                    p().child(crate::text::safe_name(&change.description).text),
                                    p().class("hint").child(move || {
                                        let date = date_only(ui, change.effective_at);
                                        fill(ui.texts().policy_date, date)
                                    }),
                                )),
                                text_button(Tone::Plain, ui.t(|t| t.policy_read), move || {
                                    ui.dialog.set(Some(Dialog::Link(change.url.clone())));
                                }),
                            ))
                        })
                        .collect_view(),
                ),
                text_button(Tone::Primary, ui.t(|t| t.policy_accept), move || {
                    ui.ask(Command::AcceptPolicyChanges, move |_| {
                        changes.try_set(Vec::new());
                    });
                }),
            ))
        })
    })
    .into_any()
}

fn server_unread(ui: Ui, server: &ServerId) -> (bool, u32) {
    ui.channels.with(|all| {
        all.values()
            .filter(|c| c.server.as_ref() == Some(server))
            .fold((false, 0), |(unread, count), c| {
                (unread || c.unread, count + c.mentions)
            })
    })
}

fn server_rail() -> AnyView {
    let ui = ui();
    let is_home = Memo::new(move |_| ui.server.with(Option::is_none));
    nav()
        .class("rail")
        .aria_label(ui.t(|t| t.servers))
        .child((
            button()
                .r#type("button")
                .class("rail-item home")
                .class(("active", move || is_home.get()))
                .attr("aria-current", move || is_home.get().then_some("true"))
                .aria_label(ui.t(|t| t.home))
                .title(ui.t(|t| t.home))
                .on(ev::click, move |_| {
                    ui.server.set(None);
                    ui.route.set(Route::Friends);
                })
                .child((icon(Icon::Home), ui.t(|t| t.home))),
            For(ForProps::builder()
                .each(move || {
                    ui.servers
                        .with(|all| all.iter().map(|s| s.id.clone()).collect::<Vec<_>>())
                })
                .key(Clone::clone)
                .children(rail_server)
                .build()),
            button()
                .r#type("button")
                .class("rail-item")
                .aria_label(ui.t(|t| t.add_server))
                .title(ui.t(|t| t.add_server))
                .on(ev::click, move |_| ui.dialog.set(Some(Dialog::AddServer)))
                .child(icon(Icon::Plus)),
        ))
        .into_any()
}

fn rail_server(id: ServerId) -> AnyView {
    let ui = ui();
    let view = Memo::new({
        let id = id.clone();
        move |_| ui.server_view(&id)
    });
    let name = move || {
        view.with(|s| {
            s.as_ref()
                .map(|s| crate::text::plain_name(&s.name))
                .unwrap_or_default()
        })
    };
    let state = Memo::new({
        let id = id.clone();
        move |_| server_unread(ui, &id)
    });
    let active = Memo::new({
        let id = id.clone();
        move |_| ui.server.with(|s| s.as_ref() == Some(&id))
    });
    let seed = id.as_str().to_owned();
    button()
        .r#type("button")
        .class("rail-item")
        .class(("active", move || active.get()))
        .class(("unread", move || state.get().0))
        .attr("aria-current", move || active.get().then_some("true"))
        .title(name)
        .aria_label(move || {
            let (unread, mentions) = state.get();
            let mut text = name();
            if mentions > 0 {
                text.push_str(", ");
                text.push_str(&fill(ui.texts().mentions_count, mentions));
            } else if unread {
                text.push_str(", ");
                text.push_str(ui.texts().unread);
            }
            text
        })
        .on(ev::click, move |_| {
            ui.server.set(Some(id.clone()));
            // Open the first text channel: an empty page helps nobody.
            let first = view.with_untracked(|s| {
                let server = s.as_ref()?;
                let listed = server
                    .channels
                    .iter()
                    .chain(server.categories.iter().flat_map(|c| &c.channels));
                ui.channels.with_untracked(|all| {
                    listed
                        .filter_map(|id| all.get(id))
                        .find(|c| c.kind == ChannelKind::ServerText)
                        .map(|c| c.id.clone())
                })
            });
            if let Some(channel) = first {
                let keep_nav = ui.nav_open.get_untracked();
                ui.open(channel);
                ui.nav_open.set(keep_nav);
            }
        })
        .child((
            round_picture(
                move || view.with(|s| s.as_ref()?.icon.clone()),
                name,
                seed,
                "server-icon",
            ),
            count_bubble(move || state.get().1),
        ))
        .into_any()
}

fn count_bubble(count: impl Fn() -> u32 + Send + Sync + 'static) -> AnyView {
    (move || {
        let count = count();
        (count > 0).then(|| {
            span()
                .class("bubble")
                .aria_hidden("true")
                .child(if count > 99 {
                    "99+".to_owned()
                } else {
                    count.to_string()
                })
        })
    })
    .into_any()
}

fn side_panel() -> AnyView {
    let ui = ui();
    div()
        .class("side")
        .child((
            move || match ui.server.get() {
                None => home_panel(),
                Some(server) => server_panel(server),
            },
            me_bar(),
        ))
        .into_any()
}

fn home_panel() -> AnyView {
    let ui = ui();
    let list = Memo::new(move |_| {
        ui.channels.with(|all| {
            let mut found: Vec<_> = all
                .values()
                .filter(|c| c.server.is_none())
                .map(|c| {
                    let notes = c.kind == ChannelKind::SavedNotes;
                    (Reverse(notes), Reverse(c.last_message_at), c.id.clone())
                })
                .collect();
            found.sort();
            found.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>()
        })
    });
    nav()
        .class("panel")
        .aria_label(ui.t(|t| t.conversations))
        .child((
            div().class("panel-head").child((
                h2().child(ui.t(|t| t.conversations)),
                icon_button(Icon::Plus, ui.t(|t| t.new_group), move || {
                    ui.dialog.set(Some(Dialog::NewGroup));
                }),
            )),
            button()
                .r#type("button")
                .class("search-button")
                .on(ev::click, move |_| ui.dialog.set(Some(Dialog::Search)))
                .child((icon(Icon::Search), ui.t(|t| t.search))),
            For(ForProps::builder()
                .each(move || list.get())
                .key(Clone::clone)
                .children(channel_item)
                .build()),
            move || {
                // The notes alone are not a conversation with somebody.
                let alone = list.with(|ids| {
                    ui.channels.with_untracked(|all| {
                        ids.iter()
                            .filter_map(|id| all.get(id))
                            .all(|c| c.kind == ChannelKind::SavedNotes)
                    })
                });
                alone.then(|| {
                    p().class("hint pad")
                        .child(ui.t_or_loading(|t| t.no_conversation))
                })
            },
        ))
        .into_any()
}

fn channel_item(id: ChannelId) -> AnyView {
    let ui = ui();
    let view = Memo::new({
        let id = id.clone();
        move |_| ui.channel(&id)
    });
    let active = Memo::new({
        let id = id.clone();
        move |_| {
            ui.route
                .with(|r| matches!(r, Route::Channel(open) if *open == id))
        }
    });
    let unread = Memo::new(move |_| view.with(|c| c.as_ref().is_some_and(|c| c.unread)));
    let mentions = Memo::new(move |_| view.with(|c| c.as_ref().map_or(0, |c| c.mentions)));
    let name = Memo::new(move |_| {
        view.with(|c| c.as_ref().map(|c| ui.channel_name(c)).unwrap_or_default())
    });
    let shape = Memo::new(move |_| {
        view.with(|c| {
            c.as_ref()
                .map(|c| (c.kind, ui.other_person(c), c.icon.clone()))
        })
    });
    // Channels of a server are always in clear: the line would repeat itself.
    let private = Memo::new(move |_| {
        view.with(|c| {
            let c = c.as_ref().filter(|c| c.server.is_none())?;
            Some(c.security.badge())
        })
    });
    let seed = id.as_str().to_owned();
    button()
        .r#type("button")
        .class("channel")
        .class(("with-state", move || private.get().is_some()))
        .class(("active", move || active.get()))
        .class(("unread", move || unread.get()))
        .attr("aria-current", move || active.get().then_some("page"))
        .on(ev::click, move |_| ui.open(id.clone()))
        .child((
            move || match shape.get() {
                Some((ChannelKind::Direct, Some(user), _)) => avatar(user, true),
                Some((ChannelKind::Group, _, media)) => round_picture(
                    move || media.clone(),
                    move || name.get(),
                    seed.clone(),
                    "avatar",
                ),
                Some((ChannelKind::SavedNotes, ..)) => icon(Icon::Note).into_any(),
                Some((ChannelKind::ServerVoice, ..)) => icon(Icon::Voice).into_any(),
                _ => icon(Icon::Hash).into_any(),
            },
            span().class("channel-main").child((
                span().class("ellipsis").child(move || name.get()),
                move || {
                    private.get().map(|badge| {
                        span()
                            .class("channel-state")
                            .child((security::badge_icon(badge), security::badge_text(ui, badge)))
                    })
                },
            )),
            move || {
                unread.get().then(|| {
                    span()
                        .class("dot")
                        .role("img")
                        .aria_label(ui.t(|t| t.unread))
                })
            },
            count_bubble(move || mentions.get()),
        ))
        .into_any()
}

fn server_panel(id: ServerId) -> AnyView {
    let ui = ui();
    let view = Memo::new({
        let id = id.clone();
        move |_| ui.server_view(&id)
    });
    let can_manage =
        Memo::new(move |_| view.with(|s| s.as_ref().is_some_and(|s| s.abilities.manage_channel)));
    let new_channel = id.clone();
    let has_unread = Memo::new({
        let id = id.clone();
        move |_| server_unread(ui, &id).0
    });
    let read = id.clone();
    nav()
        .class("panel")
        .aria_label(ui.t(|t| t.channels))
        .child((
            div().class("panel-head").child((
                h2().class("ellipsis")
                    .child(move || view.with(|s| s.as_ref().map(|s| name_view(&s.name)))),
                move || {
                    let id = new_channel.clone();
                    can_manage.get().then(|| {
                        icon_button(Icon::Plus, ui.t(|t| t.new_channel), move || {
                            ui.dialog.set(Some(Dialog::NewChannel(id.clone())));
                        })
                    })
                },
                move || {
                    let id = read.clone();
                    has_unread.get().then(|| {
                        icon_button(Icon::Check, ui.t(|t| t.mark_all_read), move || {
                            ui.mark_server_read(id.clone());
                        })
                    })
                },
                icon_button(Icon::Gear, ui.t(|t| t.server_settings), move || {
                    ui.dialog.set(Some(Dialog::ServerSettings(id.clone())));
                }),
            )),
            For(ForProps::builder()
                .each(move || {
                    view.with(|s| s.as_ref().map(|s| s.channels.clone()).unwrap_or_default())
                })
                .key(Clone::clone)
                .children(server_channel)
                .build()),
            move || {
                view.with(|s| s.as_ref().map(|s| s.categories.clone()).unwrap_or_default())
                    .into_iter()
                    .map(|category| {
                        section().class("category").child((
                            h3().child(name_view(&category.title)),
                            category
                                .channels
                                .into_iter()
                                .map(server_channel)
                                .collect_view(),
                        ))
                    })
                    .collect_view()
            },
        ))
        .into_any()
}

/// A category can name a channel that the user cannot see.
fn server_channel(id: ChannelId) -> AnyView {
    let ui = ui();
    let known = Memo::new({
        let id = id.clone();
        move |_| ui.channels.with(|all| all.contains_key(&id))
    });
    (move || known.get().then(|| channel_item(id.clone()))).into_any()
}

fn me_bar() -> AnyView {
    let ui = ui();
    div()
        .class("me-bar")
        .child((
            move || {
                ui.me.get().map(|me| {
                    let profile = me.clone();
                    button()
                        .r#type("button")
                        .class("me")
                        .on(ev::click, move |_| {
                            ui.dialog.set(Some(Dialog::Profile(profile.clone())));
                        })
                        .child((
                            avatar(me.clone(), true),
                            span().class("ellipsis").child(user_name(me, None)),
                        ))
                })
            },
            icon_button(Icon::Lock, ui.t(|t| t.lock), move || ui.act(Command::Lock)),
            icon_button(Icon::Gear, ui.t(|t| t.settings), move || {
                ui.dialog.set(Some(Dialog::Settings));
            }),
        ))
        .into_any()
}

pub fn menu_button() -> AnyView {
    let ui = ui();
    span()
        .class("only-small")
        .child(icon_button(Icon::Menu, ui.t(|t| t.menu), move || {
            ui.nav_open.update(|open| *open = !*open);
        }))
        .into_any()
}

fn friends() -> AnyView {
    let ui = ui();
    let username = RwSignal::new(String::new());
    div()
        .class("page sheet")
        .child((
            header()
                .class("top glass")
                .child((menu_button(), h1().child(ui.t(|t| t.friends)))),
            div()
                .id("messages")
                .tabindex("-1")
                .class("page-body")
                .child((
                    form_view(
                        move || {
                            let name = username.get_untracked();
                            if name.trim().is_empty() {
                                return;
                            }
                            let command = Command::AddFriendByName {
                                username: name.trim().to_owned(),
                            };
                            ui.ask(command, move |_| {
                                username.set(String::new());
                                ui.toast(ui.texts().friend_sent, false);
                            });
                        },
                        div().class("row end").child((
                            field(ui.t(|t| t.friend_add_label), "text", username),
                            button()
                                .r#type("submit")
                                .class("button primary")
                                .child(ui.t(|t| t.friend_add)),
                        )),
                    ),
                    people(Relationship::Incoming, ui.t(|t| t.friends_incoming)),
                    people(Relationship::Outgoing, ui.t(|t| t.friends_outgoing)),
                    people(Relationship::Friend, ui.t(|t| t.friends_all)),
                    people(Relationship::Blocked, ui.t(|t| t.friends_blocked)),
                )),
        ))
        .into_any()
}

fn people(
    relationship: Relationship,
    title: impl Fn() -> &'static str + Copy + Send + Sync + 'static,
) -> AnyView {
    let ui = ui();
    let list = Memo::new(move |_| {
        ui.users.with(|all| {
            let mut found: Vec<_> = all
                .values()
                .filter(|u| u.relationship == relationship)
                .map(|u| {
                    let offline = matches!(u.presence, Presence::Offline | Presence::Invisible);
                    (offline, u.shown_name().to_lowercase(), u.id.clone())
                })
                .collect();
            found.sort();
            found.into_iter().map(|(_, _, id)| id).collect::<Vec<_>>()
        })
    });
    (move || {
        let people = list.get();
        if people.is_empty() && relationship != Relationship::Friend {
            return None;
        }
        Some(section().class("people").child((
            h2().child(move || format!("{} ({})", title(), list.with(Vec::len))),
            if people.is_empty() {
                Either::Left(p().class("hint").child(ui.t_or_loading(|t| t.none)))
            } else {
                Either::Right(
                    ul().child(
                        people
                            .into_iter()
                            .map(|id| person(id, relationship))
                            .collect_view(),
                    ),
                )
            },
        )))
    })
    .into_any()
}

fn person(id: UserId, relationship: Relationship) -> AnyView {
    let ui = ui();
    let act = {
        let id = id.clone();
        move |action| {
            ui.act(Command::Friend {
                user: id.clone(),
                action,
            });
        }
    };
    let (yes, no, open, profile) = (act.clone(), act, id.clone(), id.clone());
    let buttons = match relationship {
        Relationship::Incoming => (
            text_button(Tone::Primary, ui.t(|t| t.accept), move || {
                yes(FriendAction::Add);
            }),
            text_button(Tone::Plain, ui.t(|t| t.refuse), move || {
                no(FriendAction::Remove);
            }),
        )
            .into_any(),
        Relationship::Outgoing => text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
            no(FriendAction::Remove);
        })
        .into_any(),
        Relationship::Blocked => text_button(Tone::Plain, ui.t(|t| t.unblock), move || {
            no(FriendAction::Unblock);
        })
        .into_any(),
        _ => text_button(Tone::Plain, ui.t(|t| t.send_message), move || {
            open_direct(ui, open.clone());
        })
        .into_any(),
    };
    li().class("person")
        .child((
            button()
                .r#type("button")
                .class("person-main")
                .on(ev::click, move |_| {
                    ui.dialog.set(Some(Dialog::Profile(profile.clone())));
                })
                .child((
                    avatar(id.clone(), true),
                    span().class("ellipsis").child(user_name(id, None)),
                )),
            buttons,
        ))
        .into_any()
}

pub fn open_direct(ui: Ui, user: UserId) {
    ui.ask(Command::OpenDirect { user }, move |reply| {
        if let Reply::Channel(channel) = reply {
            let id = channel.id.clone();
            ui.channels
                .update(|all| drop(all.insert(id.clone(), *channel)));
            ui.dialog.set(None);
            ui.open(id);
        }
    });
}
