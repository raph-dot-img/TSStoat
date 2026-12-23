//! Privacy of a conversation: badge, state and decisions.
use crate::api;
use crate::i18n::{Texts, fill};
use crate::state::{Dialog, Ui, ui};
use crate::widgets::*;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use leptos::svg;
use tss_ipc::*;

pub fn badge_text(ui: Ui, badge: Badge) -> &'static str {
    let t = ui.texts();
    match badge {
        Badge::EncryptedVerified => t.badge_verified,
        Badge::EncryptedUnverified => t.badge_unverified,
        Badge::Clear => t.badge_clear,
    }
}

pub fn trust_text(ui: Ui, trust: Trust) -> &'static str {
    let t = ui.texts();
    match trust {
        Trust::Verified => t.trust_verified,
        Trust::Unverified => t.trust_unverified,
        Trust::KeyChanged => t.trust_changed,
    }
}

/// Icon and text, never a colour alone (SPEC section 9).
pub fn badge(ui: Ui, badge: Badge) -> AnyView {
    let class = match badge {
        Badge::EncryptedVerified => "badge verified",
        Badge::EncryptedUnverified => "badge encrypted",
        Badge::Clear => "badge clear",
    };
    span()
        .class(class)
        .child((badge_icon(badge), badge_text(ui, badge)))
        .into_any()
}

pub fn badge_icon(badge: Badge) -> impl IntoView {
    icon(match badge {
        Badge::EncryptedVerified => Icon::LockCheck,
        Badge::EncryptedUnverified => Icon::Lock,
        Badge::Clear => Icon::Unlock,
    })
}

/// Who can read the next message, in one sentence, with its look.
fn readers(ui: Ui, c: &ChannelView) -> (&'static str, Icon, String) {
    let t = ui.texts();
    let s = &c.security;
    if s.block.is_some() || matches!(s.state, EncryptionState::NeedsRekey) {
        return ("note bad", Icon::Warning, t.reads_nobody.to_owned());
    }
    let direct = |text| fill(text, ui.channel_name(c));
    let group = c.kind == ChannelKind::Group;
    match s.badge() {
        Badge::EncryptedVerified => (
            "note verified",
            Icon::LockCheck,
            if group {
                t.reads_verified_group.to_owned()
            } else {
                direct(t.reads_verified_direct)
            },
        ),
        Badge::EncryptedUnverified => (
            "note encrypted",
            Icon::Lock,
            if group {
                t.reads_unverified_group.to_owned()
            } else {
                direct(t.reads_unverified_direct)
            },
        ),
        Badge::Clear => (
            "note clear",
            Icon::Unlock,
            match c.kind {
                ChannelKind::Direct => direct(t.reads_clear_direct),
                ChannelKind::Group => t.reads_clear_group.to_owned(),
                ChannelKind::SavedNotes => t.reads_clear_notes.to_owned(),
                ChannelKind::ServerText | ChannelKind::ServerVoice => {
                    t.reads_clear_server.to_owned()
                }
            },
        ),
    }
}

/// Panel "Who can read?". On a small screen, the badge of the header opens it.
pub fn reader_panel(
    id: ChannelId,
    view: Memo<Option<ChannelView>>,
    open: RwSignal<bool>,
) -> AnyView {
    let ui = ui();
    // An order that disappears gives the focus back to the body: Escape must
    // still close the panel.
    let listener = window_event_listener(ev::keydown, move |e| {
        let here = document().active_element().is_none_or(|focused| {
            focused.tag_name() == "BODY" || focused.closest("#readers").is_ok_and(|p| p.is_some())
        });
        if e.key() == "Escape" && here && open.get_untracked() {
            open.set(false);
            crate::dialogs::focus_by_id("readers-button");
        }
    });
    on_cleanup(move || listener.remove());
    section()
        .id("readers")
        .class("readers soft-glass")
        .class(("open", move || open.get()))
        .tabindex("-1")
        .aria_label(ui.t(|t| t.who_reads))
        .child((
            h2().child(ui.t(|t| t.who_reads)),
            move || {
                view.with(|c| {
                    c.as_ref().map(|c| {
                        let (class, drawing, text) = readers(ui, c);
                        p().class(class).child((icon(drawing), span().child(text)))
                    })
                })
            },
            p().class("hint").child(ui.t(|t| t.reads_next)),
            encryption_actions(id, view, open),
            p().class("hint").child(ui.t(|t| t.reads_metadata)),
        ))
        .into_any()
}

/// What happens to the next message. It stays next to the text area (I4).
pub fn composer_line(security: Memo<ConversationSecurity>) -> AnyView {
    let ui = ui();
    div()
        .class("privacy")
        .id("privacy-state")
        .role("status")
        .child(move || {
            security.with(|s| {
                let t = ui.texts();
                let text = if s.block.is_some() {
                    t.next_blocked
                } else if s.state.next_message() == Privacy::Encrypted {
                    t.next_encrypted
                } else {
                    t.next_clear
                };
                (badge(ui, s.badge()), span().child(text))
            })
        })
        .into_any()
}

fn timer_text(ui: Ui, seconds: Option<u32>) -> String {
    let t = ui.texts();
    let value = match seconds {
        None | Some(0) => t.timer_off.to_owned(),
        Some(3_600) => t.hour.to_owned(),
        Some(86_400) => t.day.to_owned(),
        Some(604_800) => t.week.to_owned(),
        Some(other) => format!("{other} s"),
    };
    fill(t.timer_now, value)
}

/// Orders of the panel, as the state permits them.
fn encryption_actions(
    id: ChannelId,
    view: Memo<Option<ChannelView>>,
    open: RwSignal<bool>,
) -> AnyView {
    let ui = ui();
    let kind = Memo::new(move |_| view.with(|c| c.as_ref().map(|c| c.kind)));
    let state = Memo::new(move |_| view.with(|c| c.as_ref().map(|c| c.security.state)));
    let seconds =
        Memo::new(move |_| view.with(|c| c.as_ref().and_then(|c| c.security.timer_seconds)));
    (move || {
        let possible = match kind.get() {
            Some(ChannelKind::Direct) => ui.has(Feature::DirectEncryption),
            Some(ChannelKind::Group) => ui.has(Feature::GroupEncryption),
            _ => false,
        };
        if !possible {
            return None;
        }
        let id = id.clone();
        let other = view.with(|c| c.as_ref().and_then(|c| ui.other_person(c)));
        match state.get()? {
            EncryptionState::Plain => Some(
                text_button(Tone::Primary, ui.t(|t| t.encrypt_enable), move || {
                    ui.act(Command::OfferEncryption {
                        channel: id.clone(),
                    });
                    // This button disappears, and the answer shows under the header.
                    let narrow = open.get_untracked();
                    open.set(false);
                    crate::dialogs::focus_by_id(if narrow { "readers-button" } else { "readers" });
                })
                .into_any(),
            ),
            EncryptionState::Encrypted | EncryptionState::KeyChanged => Some(
                (
                    other.map(|user| {
                        text_button(Tone::Plain, ui.t(|t| t.safety_number), move || {
                            ui.dialog.set(Some(Dialog::Safety(user.clone())));
                        })
                    }),
                    ui.has(Feature::DisappearingMessages).then(|| {
                        (
                            p().class("reader-timer")
                                .child((icon(Icon::Clock), move || timer_text(ui, seconds.get()))),
                            text_button(Tone::Plain, ui.t(|t| t.timer), move || {
                                ui.dialog.set(Some(Dialog::Timer(id.clone())));
                            }),
                        )
                    }),
                )
                    .into_any(),
            ),
            _ => None,
        }
    })
    .into_any()
}

fn names(ui: Ui, users: &[UserId]) -> AnyView {
    ul().class("names")
        .child(
            users
                .iter()
                .map(|id| {
                    let id = id.clone();
                    let shown = id.clone();
                    li().child(
                        button()
                            .r#type("button")
                            .class("link")
                            .on(ev::click, move |_| {
                                ui.dialog.set(Some(Dialog::Profile(id.clone())));
                            })
                            .child(user_name(shown, None)),
                    )
                })
                .collect_view(),
        )
        .into_any()
}

/// Decisions that the state of the conversation asks for.
pub fn notices(id: ChannelId, security: Memo<ConversationSecurity>) -> AnyView {
    let ui = ui();
    (move || {
        let s = security.get();
        let t = ui.texts();
        let mut out: Vec<AnyView> = Vec::new();

        match &s.block {
            Some(SendBlock::KeyChanged { changes }) => {
                for change in changes {
                    out.push(key_changed(ui, &id, change));
                }
            }
            Some(SendBlock::NewMembers { users, list }) => {
                let command = Command::ConfirmMembers {
                    channel: id.clone(),
                    list: list.clone(),
                };
                out.push(
                    div()
                        .class("notice danger")
                        .role("alert")
                        .child((
                            strong().child(t.new_members_title),
                            p().child(t.new_members_body),
                            names(ui, users),
                            text_button(Tone::Plain, ui.t(|t| t.new_members_accept), move || {
                                ui.act(command.clone());
                            }),
                        ))
                        .into_any(),
                );
            }
            Some(SendBlock::NeedsRekey) => {
                let channel = id.clone();
                out.push(
                    div()
                        .class("notice danger")
                        .role("alert")
                        .child((
                            p().child(t.needs_rekey),
                            text_button(Tone::Primary, ui.t(|t| t.renew_session), move || {
                                ui.act(Command::RenewSession {
                                    channel: channel.clone(),
                                });
                            }),
                        ))
                        .into_any(),
                );
            }
            Some(SendBlock::EncryptedElsewhere) => {
                let channel = id.clone();
                out.push(
                    div()
                        .class("notice danger")
                        .role("alert")
                        .child((
                            p().child(t.encrypted_elsewhere),
                            text_button(Tone::Plain, ui.t(|t| t.allow_clear), move || {
                                ui.act(Command::AllowClear {
                                    channel: channel.clone(),
                                });
                            }),
                        ))
                        .into_any(),
                );
            }
            Some(block @ (SendBlock::PersonChanged | SendBlock::Unavailable)) => out.push(
                p().class("notice danger")
                    .role("alert")
                    .child(match block {
                        SendBlock::PersonChanged => t.person_changed,
                        _ => t.state_unavailable,
                    })
                    .into_any(),
            ),
            None => {}
        }

        let expiry = |at: Option<TimestampMs>| {
            at.map(|at| {
                p().class("hint")
                    .child(fill(t.offer_expires, date_time(ui, at)))
            })
        };
        if s.members_differ {
            out.push(
                div()
                    .class("notice danger")
                    .role("alert")
                    .child(p().child(t.members_differ))
                    .into_any(),
            );
        }
        if s.state == EncryptionState::OfferSent || s.renewal_sent {
            let text = if s.renewal_sent {
                t.renewal_sent
            } else {
                t.encrypt_offer_sent
            };
            let channel = id.clone();
            out.push(
                div()
                    .class("notice")
                    .child((
                        p().child(text),
                        expiry(s.own_offer_expires_at),
                        text_button(Tone::Plain, ui.t(|t| t.offer_cancel), move || {
                            ui.act(Command::CancelOffer {
                                channel: channel.clone(),
                            });
                        }),
                    ))
                    .into_any(),
            );
        }
        if s.state == EncryptionState::OfferReceived || s.renewal_offered {
            let text = if s.renewal_offered {
                t.renewal_offered
            } else {
                t.encrypt_offer_received
            };
            let (yes, no) = (id.clone(), id.clone());
            let other = ui
                .channel(&id)
                .map(|c| ui.channel_name(&c))
                .unwrap_or_default();
            out.push(
                div()
                    .class("notice")
                    .role("alert")
                    .child((
                        p().child(fill(text, other)),
                        expiry(s.offer_expires_at),
                        div().class("row").child((
                            text_button(Tone::Primary, ui.t(|t| t.accept), move || {
                                ui.act(Command::AcceptOffer {
                                    channel: yes.clone(),
                                });
                            }),
                            text_button(Tone::Plain, ui.t(|t| t.refuse), move || {
                                ui.act(Command::DeclineOffer {
                                    channel: no.clone(),
                                });
                            }),
                        )),
                    ))
                    .into_any(),
            );
        }

        if !s.missing_members.is_empty() && s.badge() == Badge::Clear {
            out.push(
                div()
                    .class("notice")
                    .child((p().child(t.encrypt_missing), names(ui, &s.missing_members)))
                    .into_any(),
            );
        }

        if s.end_requested_by.as_ref().is_some_and(|by| ui.is_me(by)) {
            out.push(
                div()
                    .class("notice")
                    .child(p().child(t.end_requested_by_me))
                    .into_any(),
            );
        }
        if let Some(by) = s.end_requested_by.as_ref().filter(|by| !ui.is_me(by)) {
            let command = Command::EndEncryption {
                channel: id.clone(),
            };
            out.push(
                div()
                    .class("notice danger")
                    .role("alert")
                    .child((
                        p().child(fill(t.end_requested, ui.name(by))),
                        text_button(Tone::Danger, ui.t(|t| t.end_encryption), move || {
                            ui.confirm(ui.texts().end_encryption_confirm, command.clone());
                        }),
                    ))
                    .into_any(),
            );
        }
        out
    })
    .into_any()
}

/// The first choice is to compare the number, never to continue (7.7).
fn key_changed(ui: Ui, channel: &ChannelId, change: &KeyChange) -> AnyView {
    let t = ui.texts();
    let user = &change.user;
    let compare = user.clone();
    let command = Command::ConfirmKeyChange {
        channel: channel.clone(),
        user: user.clone(),
        key: change.key.clone(),
    };
    let refuse = Command::RefuseKeyChange {
        channel: channel.clone(),
        user: user.clone(),
        key: change.key.clone(),
    };
    div()
        .class("notice danger")
        .role("alert")
        .child((
            strong().child(fill(t.key_changed_title, ui.name(user))),
            p().child(t.key_changed_causes),
            div().class("row").child((
                text_button(Tone::Primary, ui.t(|t| t.safety_number), move || {
                    ui.dialog.set(Some(Dialog::Safety(compare.clone())));
                }),
                text_button(Tone::Plain, ui.t(|t| t.key_changed_accept), move || {
                    ui.confirm(ui.texts().key_changed_causes, command.clone());
                }),
                text_button(Tone::Plain, ui.t(|t| t.key_changed_refuse), move || {
                    ui.confirm(ui.texts().key_changed_refuse_confirm, refuse.clone());
                }),
            )),
        ))
        .into_any()
}

pub fn safety_dialog(user: UserId) -> AnyView {
    let ui = ui();
    let view = RwSignal::new(None::<SafetyNumberView>);
    let result = RwSignal::new(None::<QrComparison>);
    let load = {
        let user = user.clone();
        move || {
            let command = Command::GetSafetyNumber { user: user.clone() };
            ui.ask_for_dialog(command, view, |reply| match reply {
                Reply::SafetyNumber(number) => Some(number),
                _ => None,
            });
        }
    };
    // A new key can arrive while the user compares. The old digits then go.
    let state = Memo::new({
        let user = user.clone();
        move |_| {
            ui.channels.with(|all| {
                let mut found: Vec<_> = all
                    .values()
                    .filter(|c| c.recipients.contains(&user))
                    .map(|c| (c.id.clone(), c.security.trust, c.security.block.clone()))
                    .collect();
                found.sort_by(|a, b| a.0.cmp(&b.0));
                found
            })
        }
    });
    Effect::new({
        let load = load.clone();
        move |_| {
            state.with(|_| ());
            view.set(None);
            result.set(None);
            load();
        }
    });
    let title = ui.name(&user);
    (
        h2().child(ui.t(|t| t.safety_number)),
        p().child(move || fill(ui.texts().safety_intro, &title)),
        move || {
            view.get().map(|number| {
                let user = number.user.clone();
                let key = number.key.clone();
                let compare = (user.clone(), key.clone());
                let verified = number.trust == Trust::Verified;
                let load = load.clone();
                (
                    digits_view(&number.digits),
                    qr(ui, &number.qr, |t| t.safety_qr),
                    p().child((strong().child(trust_text(ui, number.trust)),)),
                    div().class("row").child((
                        file_button(
                            ui.t(|t| t.safety_import),
                            "image/png,image/jpeg,image/webp",
                            move |file| {
                                let (user, key) = compare.clone();
                                ui.spawn(async move {
                                    match compare_qr(ui, user, key, file).await {
                                        Ok(value) => {
                                            result.try_set(Some(value));
                                        }
                                        Err(error) => ui.refused(&error),
                                    }
                                });
                            },
                        ),
                        text_button(
                            if verified { Tone::Plain } else { Tone::Primary },
                            move || {
                                let t = ui.texts();
                                if verified {
                                    t.unmark_verified
                                } else {
                                    t.mark_verified
                                }
                            },
                            move || {
                                let load = load.clone();
                                let command = Command::SetVerified {
                                    user: user.clone(),
                                    key: key.clone(),
                                    verified: !verified,
                                };
                                ui.ask(command, move |_| load());
                            },
                        ),
                    )),
                )
            })
        },
        move || {
            result.get().map(|value| {
                let t = ui.texts();
                let (class, text) = match value {
                    QrComparison::Match => ("note good", t.safety_match),
                    QrComparison::Mismatch => ("note bad", t.safety_mismatch),
                    QrComparison::Unreadable => ("note warn", t.safety_unreadable),
                };
                p().class(class).role("alert").child(text)
            })
        },
    )
        .into_any()
}

async fn compare_qr(
    ui: Ui,
    user: UserId,
    key: KeyRef,
    file: web_sys::File,
) -> Result<QrComparison, ApiError> {
    let image = api::upload(ui, file, false).await?.id;
    match api::send(ui, Command::CompareQr { user, key, image }).await? {
        Reply::QrComparison(result) => Ok(result),
        _ => Err(ErrorCode::Internal.into()),
    }
}

/// Dark cells as one path, on a light margin of four cells.
pub fn qr(ui: Ui, matrix: &QrMatrix, label: fn(&'static Texts) -> &'static str) -> AnyView {
    let width = matrix.width as usize;
    if width == 0 || matrix.cells.len() != width * width {
        return ().into_any();
    }
    let mut path = String::new();
    for (index, _) in matrix.cells.iter().enumerate().filter(|(_, dark)| **dark) {
        path.push_str(&format!(
            "M{} {}h1v1h-1z",
            index % width + 4,
            index / width + 4
        ));
    }
    let side = width + 8;
    svg::svg()
        .attr("class", "qr")
        .attr("viewBox", format!("0 0 {side} {side}"))
        .attr("role", "img")
        .attr("aria-label", ui.t(label))
        .child(svg::path().attr("d", path))
        .into_any()
}

pub fn timer_dialog(channel: ChannelId) -> AnyView {
    let ui = ui();
    let current = ui
        .channels
        .with_untracked(|all| all.get(&channel).and_then(|c| c.security.timer_seconds));
    let value = RwSignal::new(current.unwrap_or(0).to_string());
    (
        h2().child(ui.t(|t| t.timer)),
        p().child(ui.t(|t| t.timer_limit)),
        choice(
            ui.t(|t| t.timer),
            move || {
                let t = ui.texts();
                [
                    ("0", t.timer_off),
                    ("3600", t.hour),
                    ("86400", t.day),
                    ("604800", t.week),
                ]
                .map(|(key, text)| (key.to_owned(), text.to_owned()))
                .into()
            },
            move || value.get(),
            move |new| value.set(new),
        ),
        text_button(Tone::Primary, ui.t(|t| t.save), move || {
            let seconds = value.get_untracked().parse().ok().filter(|s| *s > 0);
            let command = Command::SetTimer {
                channel: channel.clone(),
                seconds,
            };
            ui.ask(command, move |_| ui.dialog.set(None));
        }),
    )
        .into_any()
}
