//! Settings of a channel, a server and its members.
use crate::api;
use crate::chat::load_members;
use crate::i18n::Texts;
use crate::state::{Dialog, Ui, ui};
use crate::widgets::*;
use leptos::ev;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;

/// Permission bits of Stoat: `crates/core/permissions/src/models/channel.rs`.
/// The text is the name that Stoat uses, in both languages of the interface.
const PERMISSIONS: [(u32, &str, &str, bool); 28] = [
    (20, "Voir le salon", "View the channel", true),
    (21, "Lire l'historique", "Read the history", true),
    (22, "Envoyer des messages", "Send messages", true),
    (23, "Gérer les messages", "Manage messages", true),
    (25, "Inviter", "Invite others", true),
    (26, "Envoyer des aperçus", "Send embeds", true),
    (27, "Envoyer des fichiers", "Upload files", true),
    (28, "Utiliser un autre nom", "Masquerade", true),
    (29, "Réagir", "React", true),
    (37, "Mentionner tout le monde", "Mention everyone", true),
    (38, "Mentionner un rôle", "Mention roles", true),
    (39, "Ignorer le mode lent", "Bypass slowmode", true),
    (24, "Gérer les webhooks", "Manage webhooks", true),
    (0, "Gérer les salons", "Manage channels", true),
    (2, "Gérer les permissions", "Manage permissions", true),
    (1, "Gérer le serveur", "Manage the server", false),
    (3, "Gérer les rôles", "Manage roles", false),
    (4, "Gérer les emojis", "Manage emojis", false),
    (6, "Expulser", "Kick members", false),
    (7, "Bannir", "Ban members", false),
    (8, "Exclure temporairement", "Time out members", false),
    (9, "Attribuer des rôles", "Assign roles", false),
    (10, "Changer son surnom", "Change own nickname", false),
    (11, "Gérer les surnoms", "Manage nicknames", false),
    (12, "Changer son avatar", "Change own avatar", false),
    (13, "Retirer des avatars", "Remove avatars", false),
    (40, "Voir le journal", "View audit logs", false),
    (41, "Emojis d'autres serveurs", "External emojis", false),
];

/// Three states for each permission. The default of a server has only two.
fn permission_editor(
    ui: Ui,
    title: AnyView,
    start: PermissionOverride,
    server_level: bool,
    two_states: bool,
    target: PermissionTarget,
) -> AnyView {
    let value = RwSignal::new(start);
    let rows = PERMISSIONS
        .into_iter()
        .filter(|(.., in_channel)| server_level || *in_channel)
        .map(|(bit, fr, en, _)| {
            let mask = 1u64 << bit;
            let state = move || {
                value.with(|v| {
                    if v.allow & mask != 0 {
                        "allow"
                    } else if v.deny & mask != 0 || two_states {
                        "deny"
                    } else {
                        "inherit"
                    }
                })
            };
            li().class("permission").child(choice(
                move || if ui.french() { fr } else { en },
                move || {
                    let t = ui.texts();
                    let mut options = vec![("allow", t.allow), ("deny", t.deny)];
                    if !two_states {
                        options.insert(1, ("inherit", t.inherit));
                    }
                    options
                        .into_iter()
                        .map(|(key, text)| (key.to_owned(), text.to_owned()))
                        .collect()
                },
                move || state().to_owned(),
                move |new| {
                    value.update(|v| {
                        v.allow &= !mask;
                        v.deny &= !mask;
                        match new.as_str() {
                            "allow" => v.allow |= mask,
                            "deny" if !two_states => v.deny |= mask,
                            _ => {}
                        }
                    });
                },
            ))
        })
        .collect_view();
    details()
        .class("permissions")
        .child((
            summary().child(title),
            ul().child(rows),
            text_button(Tone::Primary, ui.t(|t| t.save), move || {
                let command = Command::SetPermissions {
                    target: target.clone(),
                    value: value.get_untracked(),
                };
                ui.ask(command, move |_| ui.toast(ui.texts().done, false));
            }),
        ))
        .into_any()
}

/// `Change` for an optional text: empty clears it.
fn text_change(before: Option<&str>, now: &str) -> Change<String> {
    let now = now.trim();
    if before.unwrap_or_default() == now {
        Change::Keep
    } else if now.is_empty() {
        Change::Clear
    } else {
        Change::Set(now.to_owned())
    }
}

fn name_change(before: &str, now: &str) -> Option<String> {
    let now = now.trim();
    (!now.is_empty() && now != before).then(|| now.to_owned())
}

/// Sends a picture, then runs the command that uses it.
fn change_icon(ui: Ui, file: web_sys::File, command: impl FnOnce(UploadId) -> Command + 'static) {
    ui.spawn(async move {
        let result = match api::upload_picture(ui, file).await {
            Ok(id) => api::send(ui, command(id)).await.map(|_| ()),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => ui.toast(ui.texts().done, false),
            Err(error) => ui.fail(&error),
        }
    });
}

pub const IMAGES: &str = "image/png,image/jpeg,image/gif,image/webp";

pub fn channel_dialog(id: ChannelId) -> AnyView {
    let ui = ui();
    let Some(channel) = ui.channels.with_untracked(|all| all.get(&id).cloned()) else {
        return ().into_any();
    };
    let can_edit = channel.abilities.manage_channel
        && !matches!(channel.kind, ChannelKind::Direct | ChannelKind::SavedNotes);
    let name = RwSignal::new(channel.name.clone());
    let description = RwSignal::new(channel.description.clone().unwrap_or_default());
    let nsfw = RwSignal::new(channel.nsfw);
    let busy = RwSignal::new(false);

    let edit = can_edit.then(|| {
        let old = channel.clone();
        let icon_id = id.clone();
        form_view(
            move || {
                let command = Command::EditChannel {
                    channel: old.id.clone(),
                    name: name_change(&old.name, &name.get_untracked()),
                    description: text_change(
                        old.description.as_deref(),
                        &description.get_untracked(),
                    ),
                    icon: Change::Keep,
                    nsfw: (nsfw.get_untracked() != old.nsfw).then(|| nsfw.get_untracked()),
                };
                ui.ask(command, move |_| ui.toast(ui.texts().done, false));
            },
            (
                field(ui.t(|t| t.name), "text", name),
                text_area(ui.t(|t| t.description), description),
                toggle(ui.t(|t| t.nsfw), move || nsfw.get(), move |on| nsfw.set(on)),
                div().class("row").child((
                    submit(ui.t(|t| t.save), busy),
                    file_button(ui.t(|t| t.avatar), IMAGES, move |file| {
                        let channel = icon_id.clone();
                        change_icon(ui, file, move |icon| Command::EditChannel {
                            channel,
                            name: None,
                            description: Change::Keep,
                            icon: Change::Set(icon),
                            nsfw: None,
                        });
                    }),
                )),
            ),
        )
    });

    let group = (channel.kind == ChannelKind::Group).then(|| group_members(ui, &channel));
    let invite = (channel.server.is_some() && channel.abilities.invite).then(|| {
        let channel = id.clone();
        invite_maker(ui, channel)
    });
    let permissions = (channel.server.is_some() && channel.abilities.manage_permissions)
        .then(|| channel_permissions(ui, &channel));
    // The protocol has no end of the encryption for a group.
    let can_encrypt_end =
        channel.kind == ChannelKind::Direct && channel.security.state == EncryptionState::Encrypted;
    let end = can_encrypt_end.then(|| {
        let channel = id.clone();
        text_button(Tone::Danger, ui.t(|t| t.end_encryption), move || {
            let command = Command::EndEncryption {
                channel: channel.clone(),
            };
            ui.confirm(ui.texts().end_encryption_confirm, command);
        })
    });
    let kind = channel.kind;
    let may_close = match kind {
        ChannelKind::Direct | ChannelKind::Group => true,
        ChannelKind::SavedNotes => false,
        _ => channel.abilities.manage_channel,
    };
    let close = may_close.then(|| {
        text_button(
            Tone::Danger,
            move || {
                let t = ui.texts();
                match kind {
                    ChannelKind::Direct => t.close_direct,
                    ChannelKind::Group => t.leave_group,
                    _ => t.delete_channel,
                }
            },
            move || {
                let command = Command::CloseChannel {
                    channel: id.clone(),
                };
                if kind == ChannelKind::Direct {
                    ui.act(command);
                    ui.dialog.set(None);
                } else {
                    ui.confirm(ui.texts().irreversible, command);
                }
            },
        )
    });
    (
        h2().child(ui.t(|t| t.channel_settings)),
        p().child(strong().child(untrack(|| ui.channel_name(&channel)))),
        edit,
        crate::notify::rule_editor(NotificationTarget::Channel(channel.id.clone())),
        group,
        invite,
        permissions,
        div().class("row").child((end, close)),
    )
        .into_any()
}

fn group_members(ui: Ui, channel: &ChannelView) -> AnyView {
    let i_own = untrack(|| channel.owner.as_ref().is_some_and(|o| ui.is_me(o)));
    let id = channel.id.clone();
    let add = channel.id.clone();
    section()
        .child((
            h3().child(ui.t(|t| t.members)),
            move || {
                let members = ui.channel(&id).map(|c| c.recipients).unwrap_or_default();
                ul().class("lines").child(
                    members
                        .into_iter()
                        .map(|user| {
                            let command = Command::RemoveGroupMember {
                                channel: id.clone(),
                                user: user.clone(),
                            };
                            let removable = i_own && !ui.is_me(&user);
                            li().child((
                                avatar(user.clone(), false),
                                span().class("grow").child(user_name(user, None)),
                                removable.then(|| {
                                    text_button(Tone::Danger, ui.t(|t| t.remove), move || {
                                        ui.act(command.clone());
                                    })
                                }),
                            ))
                        })
                        .collect_view(),
                )
            },
            channel.abilities.invite.then(|| {
                text_button(Tone::Plain, ui.t(|t| t.group_add), move || {
                    ui.dialog.set(Some(Dialog::AddToGroup(add.clone())));
                })
            }),
        ))
        .into_any()
}

fn invite_maker(ui: Ui, channel: ChannelId) -> AnyView {
    let made = RwSignal::new(None::<InviteView>);
    div()
        .child((
            text_button(Tone::Plain, ui.t(|t| t.new_invite), move || {
                let command = Command::CreateInvite {
                    channel: channel.clone(),
                };
                ui.ask(command, move |reply| {
                    if let Reply::Invite(invite) = reply {
                        made.try_set(Some(invite));
                    }
                });
            }),
            move || {
                made.get().map(|invite| {
                    let code = invite.code.to_string();
                    p().class("row").child((
                        code_text(&code),
                        text_button(Tone::Plain, ui.t(|t| t.copy), move || copy(ui, &code)),
                    ))
                })
            },
        ))
        .into_any()
}

pub fn code_text(text: &str) -> AnyView {
    code().class("grow").child(text.to_owned()).into_any()
}

fn channel_permissions(ui: Ui, channel: &ChannelView) -> AnyView {
    const NONE: PermissionOverride = PermissionOverride { allow: 0, deny: 0 };
    let roles = channel
        .server
        .as_ref()
        .and_then(|id| untrack(|| ui.server_view(id)))
        .map(|s| s.roles)
        .unwrap_or_default();
    section()
        .child((
            h3().child(ui.t(|t| t.permissions)),
            permission_editor(
                ui,
                span().child(ui.t(|t| t.everyone)).into_any(),
                channel.default_permissions.unwrap_or(NONE),
                false,
                false,
                PermissionTarget::ChannelDefault(channel.id.clone()),
            ),
            roles
                .into_iter()
                .map(|role| {
                    let start = channel
                        .role_permissions
                        .iter()
                        .find(|p| p.role == role.id)
                        .map_or(NONE, |p| p.permissions);
                    permission_editor(
                        ui,
                        name_view(&role.name).into_any(),
                        start,
                        false,
                        false,
                        PermissionTarget::ChannelRole(channel.id.clone(), role.id),
                    )
                })
                .collect_view(),
        ))
        .into_any()
}

pub fn new_channel(server: ServerId) -> AnyView {
    let ui = ui();
    let name = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    (
        h2().child(ui.t(|t| t.new_channel)),
        form_view(
            move || {
                if name.with_untracked(|n| n.trim().is_empty()) {
                    return;
                }
                let command = Command::CreateServerChannel {
                    server: server.clone(),
                    name: name.get_untracked().trim().to_owned(),
                };
                ui.ask(command, move |reply| {
                    ui.dialog.set(None);
                    if let Reply::Channel(channel) = reply {
                        let id = channel.id.clone();
                        ui.channels
                            .update(|all| drop(all.insert(id.clone(), *channel)));
                        ui.open(id);
                    }
                });
            },
            (
                field(ui.t(|t| t.name), "text", name),
                submit(ui.t(|t| t.create), busy),
            ),
        ),
    )
        .into_any()
}

pub type Tab = (fn(&'static Texts) -> &'static str, fn() -> AnyView);

/// Tabs: a list of buttons and one panel.
pub fn tabs(ui: Ui, list: Vec<Tab>) -> AnyView {
    let current = RwSignal::new(0usize);
    let views: Vec<_> = list.iter().map(|(_, view)| *view).collect();
    div()
        .class("tabs")
        .child((
            div().class("tab-list").role("group").child(
                list.iter()
                    .enumerate()
                    .map(|(index, (label, _))| {
                        button()
                            .r#type("button")
                            .class("channel")
                            .class(("active", move || current.get() == index))
                            .attr("aria-current", move || {
                                (current.get() == index).then_some("true")
                            })
                            .on(ev::click, move |_| current.set(index))
                            .child(ui.t(*label))
                    })
                    .collect_view(),
            ),
            div()
                .class("tab-panel")
                .child(move || views.get(current.get()).map(|view| view())),
        ))
        .into_any()
}

/// The server of the open dialog, for the tabs below.
#[derive(Clone)]
struct Subject(ServerId);

fn subject() -> (Ui, ServerId, Memo<Option<ServerView>>) {
    let ui = ui();
    let Subject(id) = expect_context();
    let this = id.clone();
    let view = Memo::new(move |_| ui.server_view(&this));
    (ui, id, view)
}

pub fn server_dialog(id: ServerId) -> AnyView {
    let ui = ui();
    provide_context(Subject(id.clone()));
    let abilities = untrack(|| ui.server_view(&id))
        .map(|s| s.abilities)
        .unwrap_or_default();
    let mut list: Vec<Tab> = vec![(|t| t.overview, overview)];
    if abilities.manage_channel {
        list.push((|t| t.categories, categories));
    }
    if abilities.manage_roles || abilities.manage_permissions {
        list.push((|t| t.roles, roles));
    }
    if abilities.manage_emojis {
        list.push((|t| t.emojis, emojis));
    }
    if abilities.manage_server {
        list.push((|t| t.invites, invites));
    }
    if abilities.ban {
        list.push((|t| t.bans, bans));
    }
    if abilities.view_audit_log {
        list.push((|t| t.audit_log, audit_log));
    }
    (h2().child(ui.t(|t| t.server_settings)), tabs(ui, list)).into_any()
}

fn overview() -> AnyView {
    let (ui, id, view) = subject();
    let Some(server) = view.get_untracked() else {
        return ().into_any();
    };
    let name = RwSignal::new(server.name.clone());
    let description = RwSignal::new(server.description.clone().unwrap_or_default());
    let busy = RwSignal::new(false);
    let i_own = untrack(|| ui.is_me(&server.owner));
    let rules = NotificationTarget::Server(id.clone());
    let (icon_id, leave) = (id.clone(), id);
    let old = server.clone();
    let edit = server.abilities.manage_server.then(|| {
        form_view(
            move || {
                let command = Command::EditServer {
                    server: old.id.clone(),
                    name: name_change(&old.name, &name.get_untracked()),
                    description: text_change(
                        old.description.as_deref(),
                        &description.get_untracked(),
                    ),
                    icon: Change::Keep,
                    categories: None,
                };
                ui.ask(command, move |_| ui.toast(ui.texts().done, false));
            },
            (
                field(ui.t(|t| t.name), "text", name),
                text_area(ui.t(|t| t.description), description),
                div().class("row").child((
                    submit(ui.t(|t| t.save), busy),
                    file_button(ui.t(|t| t.avatar), IMAGES, move |file| {
                        let server = icon_id.clone();
                        change_icon(ui, file, move |icon| Command::EditServer {
                            server,
                            name: None,
                            description: Change::Keep,
                            icon: Change::Set(icon),
                            categories: None,
                        });
                    }),
                )),
            ),
        )
    });
    (
        h3().child(name_view(&server.name)),
        server
            .description
            .as_ref()
            .map(|text| crate::rich::rich_text(text, false)),
        edit,
        crate::notify::rule_editor(rules),
        text_button(
            Tone::Danger,
            move || {
                let t = ui.texts();
                if i_own {
                    t.delete_server
                } else {
                    t.leave_server
                }
            },
            move || {
                let command = Command::LeaveServer {
                    server: leave.clone(),
                };
                ui.confirm(ui.texts().irreversible, command);
            },
        ),
    )
        .into_any()
}

/// Each channel gets a category, and the list is saved as a whole.
fn categories() -> AnyView {
    let (ui, id, view) = subject();
    let list = RwSignal::new(
        view.with_untracked(|s| s.as_ref().map(|s| s.categories.clone()))
            .unwrap_or_default(),
    );
    let name = RwSignal::new(String::new());
    let mut channels: Vec<_> = ui.channels.with_untracked(|all| {
        all.values()
            .filter(|c| c.server.as_ref() == Some(&id))
            .map(|c| (c.name.clone(), c.id.clone()))
            .collect()
    });
    channels.sort();
    (
        ul().class("lines").child(move || {
            list.get()
                .into_iter()
                .map(|category| {
                    let this = category.id.clone();
                    li().child((
                        span().class("grow").child(name_view(&category.title)),
                        text_button(Tone::Danger, ui.t(|t| t.remove), move || {
                            list.update(|all| all.retain(|c| c.id != this));
                        }),
                    ))
                })
                .collect_view()
        }),
        div().class("row end").child((
            field(ui.t(|t| t.new_category), "text", name),
            text_button(Tone::Plain, ui.t(|t| t.add), move || {
                let title = name.get_untracked().trim().to_owned();
                let key = format!("tss{:x}{}", js_sys::Date::now() as u64, ui.next_key());
                if let (false, Some(id)) = (title.is_empty(), CategoryId::new(key)) {
                    list.update(|all| {
                        all.push(CategoryView {
                            id,
                            title,
                            channels: Vec::new(),
                        });
                    });
                    name.set(String::new());
                }
            }),
        )),
        channels
            .into_iter()
            .map(|(_, channel)| {
                let (this, shown) = (channel.clone(), channel.clone());
                let title = untrack(|| ui.channel(&shown))
                    .map(|c| untrack(|| ui.channel_name(&c)))
                    .unwrap_or_default();
                div().class("row end").child((
                    span().class("grow").child(format!("# {title}")),
                    choice(
                        ui.t(|t| t.category),
                        move || {
                            let mut options = vec![(String::new(), ui.texts().none.to_owned())];
                            options.extend(list.with(|all| {
                                all.iter()
                                    .map(|c| {
                                        let title = crate::text::safe_name(&c.title).text;
                                        (c.id.to_string(), title)
                                    })
                                    .collect::<Vec<_>>()
                            }));
                            options
                        },
                        {
                            let place = Memo::new(move |_| {
                                list.with(|all| {
                                    all.iter()
                                        .find(|c| c.channels.contains(&this))
                                        .map(|c| c.id.to_string())
                                        .unwrap_or_default()
                                })
                            });
                            move || place.get()
                        },
                        move |new| {
                            list.update(|all| {
                                for category in all {
                                    category.channels.retain(|c| *c != channel);
                                    if category.id.as_str() == new {
                                        category.channels.push(channel.clone());
                                    }
                                }
                            });
                        },
                    ),
                ))
            })
            .collect_view(),
        text_button(Tone::Primary, ui.t(|t| t.save), move || {
            let command = Command::EditServer {
                server: id.clone(),
                name: None,
                description: Change::Keep,
                icon: Change::Keep,
                categories: Some(list.get_untracked()),
            };
            ui.ask(command, move |_| ui.toast(ui.texts().done, false));
        }),
    )
        .into_any()
}

fn roles() -> AnyView {
    let (ui, id, view) = subject();
    let name = RwSignal::new(String::new());
    let start = view
        .with_untracked(|s| s.as_ref().map(|s| s.default_permissions))
        .unwrap_or_default();
    let create = id.clone();
    let default = PermissionTarget::ServerDefault(id.clone());
    (
        permission_editor(
            ui,
            span().child(ui.t(|t| t.everyone)).into_any(),
            PermissionOverride {
                allow: start,
                deny: 0,
            },
            true,
            true,
            default,
        ),
        move || {
            let mut roles = view
                .with(|s| s.as_ref().map(|s| s.roles.clone()))
                .unwrap_or_default();
            roles.sort_by_key(|role| role.rank);
            let order: Vec<_> = roles.iter().map(|role| role.id.clone()).collect();
            let movable = view.with(|s| s.as_ref().is_some_and(|s| s.abilities.manage_roles));
            roles
                .into_iter()
                .enumerate()
                .map(|(place, role)| {
                    (
                        movable.then(|| role_place(ui, &id, &order, place)),
                        role_editor(ui, &id, role),
                    )
                })
                .collect_view()
        },
        div().class("row end").child((
            field(ui.t(|t| t.new_role), "text", name),
            text_button(Tone::Plain, ui.t(|t| t.create), move || {
                let title = name.get_untracked().trim().to_owned();
                if title.is_empty() {
                    return;
                }
                let command = Command::CreateRole {
                    server: create.clone(),
                    name: title,
                };
                ui.ask(command, move |_| {
                    name.try_set(String::new());
                });
            }),
        )),
    )
        .into_any()
}

/// Moves a role by one place. A higher role wins, and gives orders to the others.
fn role_place(ui: Ui, server: &ServerId, order: &[RoleId], place: usize) -> AnyView {
    let swap = |other: Option<usize>| {
        let other = other.filter(|other| *other < order.len())?;
        let mut roles = order.to_vec();
        roles.swap(place, other);
        Some(Command::OrderRoles {
            server: server.clone(),
            roles,
        })
    };
    let (up, down) = (swap(place.checked_sub(1)), swap(Some(place + 1)));
    div()
        .class("row role-place")
        .child((
            up.map(|command| {
                icon_button(Icon::Up, ui.t(|t| t.role_up), move || {
                    ui.act(command.clone());
                })
            }),
            down.map(|command| {
                icon_button(Icon::Down, ui.t(|t| t.role_down), move || {
                    ui.act(command.clone());
                })
            }),
        ))
        .into_any()
}

fn role_editor(ui: Ui, server: &ServerId, role: RoleView) -> AnyView {
    let name = RwSignal::new(role.name.clone());
    let colour = RwSignal::new(role.colour.clone().unwrap_or_default());
    let hoist = RwSignal::new(role.hoist);
    let busy = RwSignal::new(false);
    let delete = Command::DeleteRole {
        server: server.clone(),
        role: role.id.clone(),
    };
    let target = PermissionTarget::ServerRole(server.clone(), role.id.clone());
    let title = name_view(&role.name).into_any();
    let (server, old) = (server.clone(), role.clone());
    section()
        .class("role")
        .child((
            form_view(
                move || {
                    let command = Command::EditRole {
                        server: server.clone(),
                        role: old.id.clone(),
                        name: name_change(&old.name, &name.get_untracked()),
                        colour: text_change(old.colour.as_deref(), &colour.get_untracked()),
                        hoist: (hoist.get_untracked() != old.hoist).then(|| hoist.get_untracked()),
                    };
                    ui.ask(command, move |_| ui.toast(ui.texts().done, false));
                },
                (
                    div().class("row end").child((
                        field(ui.t(|t| t.name), "text", name),
                        field(ui.t(|t| t.colour), "text", colour),
                    )),
                    toggle(
                        ui.t(|t| t.hoist),
                        move || hoist.get(),
                        move |on| hoist.set(on),
                    ),
                    div().class("row").child((
                        submit(ui.t(|t| t.save), busy),
                        text_button(Tone::Danger, ui.t(|t| t.delete), move || {
                            ui.confirm(ui.texts().irreversible, delete.clone());
                        }),
                    )),
                ),
            ),
            permission_editor(
                ui,
                span()
                    .child((ui.t(|t| t.permissions), " · ", title))
                    .into_any(),
                role.permissions,
                true,
                false,
                target,
            ),
        ))
        .into_any()
}

/// The rule of Stoat for the name of an emoji.
fn emoji_name(ui: Ui, raw: &str) -> Option<String> {
    let name = raw.trim().trim_matches(':').to_lowercase();
    let good = (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'));
    if !good {
        ui.toast(ui.texts().emoji_name_rule, true);
    }
    good.then_some(name)
}

fn emojis() -> AnyView {
    let (ui, id, _) = subject();
    let name = RwSignal::new(String::new());
    let mine = id.clone();
    let list = Memo::new(move |_| {
        let mut found: Vec<_> = ui.emojis.with(|all| {
            all.values()
                .filter(|e| e.server.as_ref() == Some(&mine))
                .cloned()
                .collect()
        });
        found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        found
    });
    (
        div().class("row end").child((
            field(ui.t(|t| t.emoji_name), "text", name),
            file_button(ui.t(|t| t.emoji_add), IMAGES, move |file| {
                let Some(chosen) = emoji_name(ui, &name.get_untracked()) else {
                    return;
                };
                let server = id.clone();
                change_icon(ui, file, move |image| {
                    name.try_set(String::new());
                    Command::CreateEmoji {
                        server,
                        name: chosen,
                        image,
                    }
                });
            }),
        )),
        p().class("hint").child(ui.t(|t| t.emoji_name_rule)),
        move || {
            let found = list.get();
            if found.is_empty() {
                return p().class("hint").child(ui.t(|t| t.none)).into_any();
            }
            ul().class("lines")
                .child(
                    found
                        .into_iter()
                        .map(|emoji| emoji_line(ui, emoji))
                        .collect_view(),
                )
                .into_any()
        },
    )
        .into_any()
}

fn emoji_line(ui: Ui, emoji: EmojiView) -> AnyView {
    let name = RwSignal::new(emoji.name.clone());
    let busy = RwSignal::new(false);
    let (id, delete) = (emoji.id.clone(), emoji.id.clone());
    li().child((
        crate::rich::custom_emoji(ui, emoji.id, false),
        form_view(
            move || {
                if let Some(name) = emoji_name(ui, &name.get_untracked()) {
                    let emoji = id.clone();
                    ui.ask(Command::RenameEmoji { emoji, name }, move |_| {
                        ui.toast(ui.texts().done, false);
                    });
                }
            },
            div().class("row end").child((
                field(ui.t(|t| t.name), "text", name),
                submit(ui.t(|t| t.save), busy),
                text_button(Tone::Danger, ui.t(|t| t.delete), move || {
                    let command = Command::DeleteEmoji {
                        emoji: delete.clone(),
                    };
                    ui.confirm(ui.texts().irreversible, command);
                }),
            )),
        ),
    ))
    .into_any()
}

fn audit_text(t: &'static Texts, kind: AuditKind) -> &'static str {
    match kind {
        AuditKind::MessageDelete => t.audit_message_delete,
        AuditKind::MessageBulkDelete => t.audit_message_bulk_delete,
        AuditKind::MessagePin => t.audit_message_pin,
        AuditKind::MessageUnpin => t.audit_message_unpin,
        AuditKind::BanCreate => t.audit_ban_create,
        AuditKind::BanDelete => t.audit_ban_delete,
        AuditKind::ChannelCreate => t.audit_channel_create,
        AuditKind::ChannelEdit => t.audit_channel_edit,
        AuditKind::ChannelRolePermissionsEdit => t.audit_channel_permissions,
        AuditKind::ChannelDelete => t.audit_channel_delete,
        AuditKind::MemberEdit => t.audit_member_edit,
        AuditKind::MemberKick => t.audit_member_kick,
        AuditKind::ServerEdit => t.audit_server_edit,
        AuditKind::RoleEdit => t.audit_role_edit,
        AuditKind::RoleCreate => t.audit_role_create,
        AuditKind::RoleDelete => t.audit_role_delete,
        AuditKind::RolesReorder => t.audit_roles_reorder,
        AuditKind::InviteCreate => t.audit_invite_create,
        AuditKind::InviteDelete => t.audit_invite_delete,
        AuditKind::WebhookCreate => t.audit_webhook_create,
        AuditKind::WebhookDelete => t.audit_webhook_delete,
        AuditKind::EmojiCreate => t.audit_emoji_create,
        AuditKind::EmojiUpdate => t.audit_emoji_update,
        AuditKind::EmojiDelete => t.audit_emoji_delete,
        AuditKind::Unknown => t.audit_unknown,
    }
}

fn audit_log() -> AnyView {
    let (ui, id, view) = subject();
    let page = RwSignal::new(None::<AuditLogPage>);
    let command = Command::FetchAuditLog {
        server: id.clone(),
        before: None,
    };
    ui.ask_for_dialog(command, page, move |reply| {
        let Reply::AuditLog(found) = reply else {
            return None;
        };
        ui.learn(found.users.clone());
        Some(found)
    });
    (move || {
        let Some(found) = page.get() else {
            return p().class("hint").child(ui.t(|t| t.loading)).into_any();
        };
        if found.entries.is_empty() {
            return p().class("hint").child(ui.t(|t| t.none)).into_any();
        }
        let older = found.has_older.then(|| {
            let command = Command::FetchAuditLog {
                server: id.clone(),
                before: found.entries.last().map(|entry| entry.id.clone()),
            };
            text_button(Tone::Plain, ui.t(|t| t.audit_older), move || {
                ui.ask(command.clone(), move |reply| {
                    if let Reply::AuditLog(mut next) = reply {
                        ui.learn(std::mem::take(&mut next.users));
                        page.try_update(|page| {
                            if let Some(page) = page {
                                // A second click can bring the same entries again.
                                next.entries.retain(|e| !page.entries.contains(e));
                                page.entries.append(&mut next.entries);
                                page.has_older = next.has_older;
                            }
                        });
                    }
                });
            })
        });
        let roles = view
            .with(|s| s.as_ref().map(|s| s.roles.clone()))
            .unwrap_or_default();
        (
            ul().class("results").child(
                found
                    .entries
                    .into_iter()
                    .map(|entry| audit_line(ui, &id, &roles, entry))
                    .collect_view(),
            ),
            older,
        )
            .into_any()
    })
    .into_any()
}

fn audit_line(ui: Ui, server: &ServerId, roles: &[RoleView], entry: AuditEntryView) -> AnyView {
    let channel = entry.channel.and_then(|id| ui.channel(&id)).map(|c| c.name);
    let role = entry
        .role
        .and_then(|id| roles.iter().find(|r| r.id == id))
        .map(|r| r.name.clone());
    // The name of that time, else the name of today.
    let name = entry
        .name
        .or(role)
        .filter(|name| channel.as_ref() != Some(name));
    let server = Some(server.clone());
    li().child((
        div().class("message-head").child((
            strong().child(user_name(entry.by, server.clone())),
            span().child(move || audit_text(ui.texts(), entry.kind)),
            entry
                .count
                .map(|count| span().class("tag").child(count.to_string())),
            entry.target.map(|user| user_name(user, server)),
            channel.map(|name| span().child(("#", name_view(&name)))),
            name.map(|name| name_view(&name)),
            span().class("hint").child(move || date_time(ui, entry.at)),
        )),
        entry
            .reason
            .map(|text| p().class("hint").child(crate::text::safe_name(&text).text)),
    ))
    .into_any()
}

fn invites() -> AnyView {
    let (ui, id, _) = subject();
    let list = RwSignal::new(None::<Vec<InviteView>>);
    ui.ask_for_dialog(
        Command::ListInvites { server: id },
        list,
        |reply| match reply {
            Reply::Invites(found) => Some(found),
            _ => None,
        },
    );
    (move || {
        let Some(all) = list.get() else {
            return p().class("hint").child(ui.t(|t| t.loading)).into_any();
        };
        if all.is_empty() {
            return p().class("hint").child(ui.t(|t| t.none)).into_any();
        }
        ul().class("lines")
            .child(
                all.into_iter()
                    .map(|invite| {
                        let code = invite.code.clone();
                        let copied = invite.code.to_string();
                        li().child((
                            code_text(code.as_str()),
                            name_view(&invite.channel_name),
                            text_button(Tone::Plain, ui.t(|t| t.copy), move || {
                                copy(ui, &copied);
                            }),
                            text_button(Tone::Danger, ui.t(|t| t.delete), move || {
                                let code = code.clone();
                                let command = Command::DeleteInvite { code: code.clone() };
                                ui.ask(command, move |_| {
                                    list.try_update(|all| {
                                        all.iter_mut()
                                            .for_each(|all| all.retain(|i| i.code != code))
                                    });
                                });
                            }),
                        ))
                    })
                    .collect_view(),
            )
            .into_any()
    })
    .into_any()
}

fn bans() -> AnyView {
    let (ui, id, _) = subject();
    let list = RwSignal::new(None::<Vec<BanView>>);
    let command = Command::ListBans { server: id.clone() };
    ui.ask_for_dialog(command, list, |reply| match reply {
        Reply::Bans(found) => Some(found),
        _ => None,
    });
    (move || {
        let Some(all) = list.get() else {
            return p().class("hint").child(ui.t(|t| t.loading)).into_any();
        };
        if all.is_empty() {
            return p().class("hint").child(ui.t(|t| t.none)).into_any();
        }
        ul().class("lines")
            .child(
                all.into_iter()
                    .map(|ban| {
                        let (server, user) = (id.clone(), ban.user.id.clone());
                        li().child((
                            name_view(&ban.user.username),
                            span()
                                .class("grow hint")
                                .child(ban.reason.map(|r| crate::text::safe_name(&r).text)),
                            text_button(Tone::Plain, ui.t(|t| t.unban), move || {
                                let user = user.clone();
                                let command = Command::UnbanMember {
                                    server: server.clone(),
                                    user: user.clone(),
                                };
                                ui.ask(command, move |_| {
                                    list.try_update(|all| {
                                        all.iter_mut()
                                            .for_each(|all| all.retain(|b| b.user.id != user))
                                    });
                                });
                            }),
                        ))
                    })
                    .collect_view(),
            )
            .into_any()
    })
    .into_any()
}

pub fn member_dialog(server: ServerId, user: UserId) -> AnyView {
    let ui = ui();
    load_members(ui, server.clone());
    let (this_server, this_user) = (server.clone(), user.clone());
    let member = Memo::new(move |_| {
        ui.members
            .with(|all| all.get(&this_server)?.get(&this_user).cloned())
    });
    let profile = user.clone();
    (
        div().class("profile-head").child((
            avatar(user.clone(), true),
            h2().child(user_name(user, Some(server.clone()))),
        )),
        text_button(Tone::Plain, ui.t(|t| t.profile), move || {
            ui.dialog.set(Some(Dialog::Profile(profile.clone())));
        }),
        move || {
            let server = ui.server_view(&server)?;
            member.get().map(|member| member_tools(ui, &server, member))
        },
    )
        .into_any()
}

fn member_tools(ui: Ui, server: &ServerView, member: MemberView) -> AnyView {
    let can = server.abilities;
    let me = untrack(|| ui.is_me(&member.user));
    let is_owner = server.owner == member.user;
    let edit = {
        let (server, user) = (server.id.clone(), member.user.clone());
        move |nickname, roles, timeout_until| {
            let command = Command::EditMember {
                server: server.clone(),
                user: user.clone(),
                nickname,
                roles,
                timeout_until,
            };
            ui.ask(command, move |_| ui.toast(ui.texts().done, false));
        }
    };

    let nickname = RwSignal::new(member.nickname.clone().unwrap_or_default());
    let busy = RwSignal::new(false);
    let may_rename = if me {
        can.change_own_nickname
    } else {
        can.manage_nicknames
    };
    let rename = may_rename.then(|| {
        let (edit, old) = (edit.clone(), member.nickname.clone());
        form_view(
            move || {
                let change = text_change(old.as_deref(), &nickname.get_untracked());
                edit(change, None, Change::Keep);
            },
            div().class("row end").child((
                field(ui.t(|t| t.nickname), "text", nickname),
                submit(ui.t(|t| t.save), busy),
            )),
        )
    });

    let roles = (can.assign_roles && !server.roles.is_empty()).then(|| {
        let chosen = RwSignal::new(member.roles.clone());
        let edit = edit.clone();
        fieldset().class("choices").child((
            legend().child(ui.t(|t| t.roles)),
            server
                .roles
                .iter()
                .map(|role| {
                    let (this, id) = (role.id.clone(), role.id.clone());
                    label().class("toggle").child((
                        input()
                            .r#type("checkbox")
                            .prop("checked", move || chosen.with(|all| all.contains(&this)))
                            .on(ev::change, move |e| {
                                let on = event_target_checked(&e);
                                chosen.update(|all| {
                                    all.retain(|r| *r != id);
                                    if on {
                                        all.push(id.clone());
                                    }
                                });
                            }),
                        name_view(&role.name),
                    ))
                })
                .collect_view(),
            text_button(Tone::Plain, ui.t(|t| t.save), move || {
                edit(Change::Keep, Some(chosen.get_untracked()), Change::Keep);
            }),
        ))
    });

    let sanctions = (!me && !is_owner).then(|| {
        let now = js_sys::Date::now() as TimestampMs;
        let excluded = member.timeout_until.is_some_and(|until| until > now);
        let timeout = can.timeout.then(|| {
            const DAY_MS: TimestampMs = 24 * 3600 * 1000;
            let edit = edit.clone();
            text_button(
                Tone::Danger,
                move || {
                    let t = ui.texts();
                    if excluded { t.timeout_end } else { t.timeout }
                },
                move || {
                    let until = js_sys::Date::now() as TimestampMs + DAY_MS;
                    let change = if excluded {
                        Change::Clear
                    } else {
                        Change::Set(until)
                    };
                    edit(Change::Keep, None, change);
                },
            )
        });
        let (server_id, user) = (server.id.clone(), member.user.clone());
        let kick = can.kick.then(|| {
            let command = Command::KickMember {
                server: server_id.clone(),
                user: user.clone(),
            };
            text_button(Tone::Danger, ui.t(|t| t.kick), move || {
                ui.confirm(ui.texts().irreversible, command.clone());
            })
        });
        let reason = RwSignal::new(String::new());
        let ban = can.ban.then(|| {
            (
                field(ui.t(|t| t.reason), "text", reason),
                text_button(Tone::Danger, ui.t(|t| t.ban), move || {
                    let text = reason.get_untracked().trim().to_owned();
                    let command = Command::BanMember {
                        server: server_id.clone(),
                        user: user.clone(),
                        reason: (!text.is_empty()).then_some(text),
                    };
                    ui.confirm(ui.texts().irreversible, command);
                }),
            )
        });
        (
            excluded.then(|| {
                p().class("hint").child(format!(
                    "{} : {}",
                    ui.texts().timeout,
                    date_time(ui, member.timeout_until.unwrap_or_default())
                ))
            }),
            div().class("row").child((timeout, kick)),
            div().class("row end").child(ban),
        )
    });
    (rename, roles, sanctions).into_any()
}
