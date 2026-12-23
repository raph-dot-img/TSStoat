//! Settings of the program and of the account.
use crate::api;
use crate::gate::{limits_list, new_passphrase};
use crate::i18n::{Texts, fill};
use crate::manage::{IMAGES, Tab, tabs};
use crate::state::{Ui, ui};
use crate::widgets::*;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;

pub fn dialog() -> AnyView {
    let ui = ui();
    let mut list: Vec<Tab> = vec![
        (|t| t.set_general, general),
        (|t| t.set_profile, my_profile),
        (|t| t.set_account, crate::account::tab),
        (|t| t.set_sessions, sessions),
        (|t| t.set_security, vault),
        (|t| t.set_network, crate::network::settings),
    ];
    if untrack(|| ui.has(Feature::Devices)) {
        list.push((|t| t.set_devices, devices));
    }
    if untrack(|| ui.has(Feature::Backups)) {
        list.push((|t| t.set_backup, backup));
    }
    list.push((|t| t.set_about, about));
    (h2().child(ui.t(|t| t.settings)), tabs(ui, list)).into_any()
}

/// Changes one setting. The program answers with an event for all the pages.
fn change(ui: Ui, edit: impl FnOnce(&mut Settings)) {
    let mut settings = ui.settings.get_untracked();
    edit(&mut settings);
    ui.ask(Command::SetSettings(settings.clone()), move |_| {
        ui.settings.set(settings);
    });
}

fn switch(
    ui: Ui,
    label: fn(&'static Texts) -> &'static str,
    get: fn(&Settings) -> bool,
    set: fn(&mut Settings, bool),
) -> AnyView {
    toggle(
        ui.t(label),
        move || ui.settings.with(get),
        move |on| change(ui, |s| set(s, on)),
    )
}

fn general() -> AnyView {
    let ui = ui();
    let minutes = RwSignal::new(
        ui.settings
            .with_untracked(|s| s.auto_lock_minutes.to_string()),
    );
    let busy = RwSignal::new(false);
    (
        choice(
            ui.t(|t| t.language),
            || {
                vec![
                    ("fr".to_owned(), "Français".to_owned()),
                    ("en".to_owned(), "English".to_owned()),
                ]
            },
            move || if ui.french() { "fr" } else { "en" }.to_owned(),
            move |value| {
                let locale = if value == "en" {
                    Locale::En
                } else {
                    Locale::Fr
                };
                change(ui, |s| s.locale = locale);
            },
        ),
        choice(
            ui.t(|t| t.theme),
            move || {
                let t = ui.texts();
                [
                    ("system", t.theme_system),
                    ("light", t.theme_light),
                    ("dark", t.theme_dark),
                ]
                .map(|(key, text)| (key.to_owned(), text.to_owned()))
                .into()
            },
            move || theme_key(ui.settings.with(|s| s.theme)).to_owned(),
            move |value| {
                let theme = match value.as_str() {
                    "light" => Theme::Light,
                    "dark" => Theme::Dark,
                    _ => Theme::System,
                };
                change(ui, |s| s.theme = theme);
            },
        ),
        switch(ui, |t| t.glass, |s| s.glass, |s, on| s.glass = on),
        p().class("hint").child(ui.t(|t| t.glass_hint)),
        form_view(
            move || match minutes.get_untracked().trim().parse() {
                Ok(value @ 1..=1440) => change(ui, |s| s.auto_lock_minutes = value),
                _ => ui.fail(&ErrorCode::BadRequest.into()),
            },
            div().class("row end").child((
                field(ui.t(|t| t.auto_lock), "number", minutes),
                submit(ui.t(|t| t.save), busy),
            )),
        ),
        toggle(
            ui.t(|t| t.notifications),
            move || ui.settings.with(|s| s.notifications),
            move |on| set_notifications(ui, on),
        ),
        switch(
            ui,
            |t| t.notification_content,
            |s| s.notification_content,
            |s, on| s.notification_content = on,
        ),
        switch(
            ui,
            |t| t.typing_clear,
            |s| s.typing_in_clear,
            |s, on| s.typing_in_clear = on,
        ),
        switch(
            ui,
            |t| t.typing_encrypted,
            |s| s.typing_in_encrypted,
            |s, on| s.typing_in_encrypted = on,
        ),
        switch(
            ui,
            |t| t.read_receipts,
            |s| s.send_read_receipts,
            |s, on| s.send_read_receipts = on,
        ),
    )
        .into_any()
}

pub const fn theme_key(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

fn set_notifications(ui: Ui, on: bool) {
    if !on {
        change(ui, |s| s.notifications = false);
        return;
    }
    ui.spawn(async move {
        let granted = match web_sys::Notification::request_permission() {
            Ok(promise) => wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .is_ok_and(|answer| answer.as_string().as_deref() == Some("granted")),
            Err(_) => false,
        };
        if granted {
            change(ui, |s| s.notifications = true);
        } else {
            // Puts the box back in its real state.
            ui.settings.update(|_| {});
            ui.toast(ui.texts().notifications_denied, true);
        }
    });
}

fn my_profile() -> AnyView {
    let ui = ui();
    let Some(me) = ui
        .me
        .get_untracked()
        .and_then(|id| untrack(|| ui.user(&id)))
    else {
        return ().into_any();
    };
    let name = RwSignal::new(me.display_name.clone().unwrap_or_default());
    let status = RwSignal::new(me.status_text.clone().unwrap_or_default());
    let bio = RwSignal::new(None::<String>);
    let bio_text = RwSignal::new(String::new());
    let command = Command::FetchProfile {
        user: me.id.clone(),
    };
    ui.ask(command, move |reply| {
        if let Reply::Profile(profile) = reply {
            let text = profile.bio.unwrap_or_default();
            bio_text.try_set(text.clone());
            bio.try_set(Some(text));
        }
    });
    let busy = RwSignal::new(false);
    let changed = |before: &str, now: String| {
        let now = now.trim().to_owned();
        if now == before {
            Change::Keep
        } else if now.is_empty() {
            Change::Clear
        } else {
            Change::Set(now)
        }
    };
    let presence = RwSignal::new(me.presence);
    let keys = [
        ("online", Presence::Online),
        ("idle", Presence::Idle),
        ("focus", Presence::Focus),
        ("busy", Presence::Busy),
        ("invisible", Presence::Invisible),
    ];
    let (old_name, old_status, old_presence) = (
        me.display_name.clone().unwrap_or_default(),
        me.status_text.clone().unwrap_or_default(),
        me.presence,
    );
    (
        div().class("profile-head").child((
            avatar(me.id.clone(), true),
            div().class("row").child((
                file_button(ui.t(|t| t.avatar), IMAGES, move |file| {
                    ui.spawn(async move {
                        match api::upload_picture(ui, file).await {
                            Ok(id) => set_avatar(ui, Change::Set(id)),
                            Err(error) => ui.fail(&error),
                        }
                    });
                }),
                text_button(Tone::Plain, ui.t(|t| t.avatar_remove), move || {
                    set_avatar(ui, Change::Clear);
                }),
            )),
        )),
        form_view(
            move || {
                let new_presence = presence.get_untracked();
                let command = Command::EditProfile {
                    display_name: changed(&old_name, name.get_untracked()),
                    // Unknown until the profile arrives: then never cleared.
                    bio: match bio.get_untracked() {
                        Some(old) => changed(&old, bio_text.get_untracked()),
                        None => Change::Keep,
                    },
                    status_text: changed(&old_status, status.get_untracked()),
                    presence: (new_presence != old_presence).then_some(new_presence),
                    avatar: Change::Keep,
                };
                ui.ask(command, move |_| ui.toast(ui.texts().done, false));
            },
            (
                field(ui.t(|t| t.display_name), "text", name),
                field(ui.t(|t| t.status_text), "text", status),
                choice(
                    ui.t(|t| t.presence),
                    move || {
                        keys.iter()
                            .map(|(key, p)| ((*key).to_owned(), presence_text(ui, *p).to_owned()))
                            .collect()
                    },
                    move || {
                        let now = presence.get();
                        keys.iter()
                            .find(|(_, p)| *p == now)
                            .map_or("invisible", |(key, _)| *key)
                            .to_owned()
                    },
                    move |value| {
                        if let Some((_, found)) = keys.iter().find(|(key, _)| *key == value) {
                            presence.set(*found);
                        }
                    },
                ),
                text_area(ui.t(|t| t.bio), bio_text),
                submit(ui.t(|t| t.save), busy),
            ),
        ),
    )
        .into_any()
}

fn set_avatar(ui: Ui, avatar: Change<UploadId>) {
    let command = Command::EditProfile {
        display_name: Change::Keep,
        bio: Change::Keep,
        status_text: Change::Keep,
        presence: None,
        avatar,
    };
    ui.ask(command, move |_| ui.toast(ui.texts().done, false));
}

fn sessions() -> AnyView {
    let ui = ui();
    let list = RwSignal::new(Vec::<AccountSessionView>::new());
    // What to revoke: one session, or all the others.
    let target = RwSignal::new(None::<Option<AccountSessionId>>);
    let method = RwSignal::new(MfaMethod::Password);
    let methods = RwSignal::new(Vec::<MfaMethod>::new());
    ui.ask(Command::ListMfaMethods, move |reply| {
        if let Reply::MfaMethods(found) = reply
            && let Some(first) = found.first()
        {
            method.try_set(*first);
            methods.try_set(found);
        }
    });
    let code = RwSignal::new(String::new());
    let load = move || {
        ui.ask(Command::ListAccountSessions, move |reply| {
            if let Reply::AccountSessions(found) = reply {
                list.try_set(found);
            }
        });
    };
    load();
    (
        ul().class("lines").child(move || {
            list.get()
                .into_iter()
                .map(|session| {
                    let id = session.id.clone();
                    li().child((
                        span().class("grow").child(name_view(&session.name)),
                        if session.current {
                            span()
                                .class("tag")
                                .child(ui.t(|t| t.session_current))
                                .into_any()
                        } else {
                            text_button(Tone::Danger, ui.t(|t| t.session_revoke), move || {
                                target.set(Some(Some(id.clone())));
                            })
                            .into_any()
                        },
                    ))
                })
                .collect_view()
        }),
        div().class("row").child((
            text_button(Tone::Danger, ui.t(|t| t.session_revoke_others), move || {
                target.set(Some(None));
            }),
            text_button(Tone::Danger, ui.t(|t| t.logout), move || {
                ui.act(Command::Logout);
            }),
        )),
        move || {
            target.get().map(|session| {
                let send = move || {
                    let method = method.get_untracked();
                    let proof: SecretInput = code.get_untracked().into();
                    code.set(String::new());
                    let command = match session.clone() {
                        Some(session) => Command::RevokeAccountSession {
                            session,
                            method,
                            code: proof,
                        },
                        None => Command::RevokeOtherAccountSessions {
                            method,
                            code: proof,
                        },
                    };
                    ui.ask(command, move |_| {
                        target.try_set(None);
                        load();
                    });
                };
                let mut methods = methods.get();
                if methods.is_empty() {
                    // The instance did not say which ones it accepts.
                    methods = vec![MfaMethod::Password, MfaMethod::Totp, MfaMethod::Recovery];
                }
                form_view(
                    send,
                    (
                        p().child(ui.t(|t| t.session_proof)),
                        crate::gate::proof_fields(methods, method, code),
                        div().class("row").child((
                            submit(ui.t(|t| t.confirm), RwSignal::new(false)),
                            text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
                                target.set(None);
                            }),
                        )),
                    ),
                )
            })
        },
    )
        .into_any()
}

fn vault() -> AnyView {
    let ui = ui();
    let current = RwSignal::new(String::new());
    let (value, again) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let busy = RwSignal::new(false);
    on_cleanup(move || current.set(String::new()));
    (
        h3().child(ui.t(|t| t.passphrase_change)),
        form_view(
            move || {
                if value.get_untracked() != again.get_untracked() {
                    ui.toast(ui.texts().passphrase_mismatch, true);
                    return;
                }
                let command = Command::ChangePassphrase {
                    current: current.get_untracked().into(),
                    new: value.get_untracked().into(),
                };
                busy.set(true);
                ui.spawn(async move {
                    let result = api::send(ui, command).await;
                    busy.try_set(false);
                    match result {
                        Ok(_) => {
                            for field in [current, value, again] {
                                field.try_set(String::new());
                            }
                            ui.toast(ui.texts().done, false);
                        }
                        Err(error) => ui.fail(&error),
                    }
                });
            },
            (
                field(ui.t(|t| t.passphrase_current), "password", current),
                h4().child(ui.t(|t| t.passphrase_new)),
                new_passphrase(value, again),
                submit(ui.t(|t| t.save), busy),
            ),
        ),
    )
        .into_any()
}

/// Asks for the media of a file that the program made, then saves it.
fn save_reply(ui: Ui, reply: Reply) {
    if let Reply::File { media, name } = reply {
        ui.spawn(async move {
            match api::media(ui, &media).await {
                Ok(blob) => {
                    save_file(blob.as_str(), &name);
                    // The browser reads the blob after this function returns.
                    gloo_timers::future::TimeoutFuture::new(10_000).await;
                    drop(blob);
                }
                Err(error) => ui.fail(&error),
            }
        });
    }
}

fn devices() -> AnyView {
    let ui = ui();
    let list = RwSignal::new(Vec::<DeviceView>::new());
    let recipient = RwSignal::new(String::new());
    let made = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    ui.ask(Command::ListDevices, move |reply| {
        if let Reply::Devices(found) = reply {
            list.try_set(found);
        }
    });
    (
        ul().class("lines").child(move || {
            list.get()
                .into_iter()
                .map(|device| {
                    let revoke = |stolen| Command::RevokeDevice {
                        device: device.id.clone(),
                        stolen,
                    };
                    let (retire, stolen) = (revoke(false), revoke(true));
                    li().child((
                        span().class("grow").child(name_view(device.id.as_str())),
                        span().class("hint").child(date_time(ui, device.added_at)),
                        if device.current {
                            span()
                                .class("tag")
                                .child(ui.t(|t| t.device_current))
                                .into_any()
                        } else {
                            (
                                text_button(Tone::Plain, ui.t(|t| t.device_retire), move || {
                                    let text = ui.texts().device_retire_confirm;
                                    ui.confirm(text, retire.clone());
                                }),
                                text_button(Tone::Danger, ui.t(|t| t.device_stolen), move || {
                                    let text = ui.texts().device_revoke_confirm;
                                    ui.confirm(text, stolen.clone());
                                }),
                            )
                                .into_any()
                        },
                    ))
                })
                .collect_view()
        }),
        h3().child(ui.t(|t| t.device_link_old)),
        p().child(ui.t(|t| t.device_link_warn)),
        form_view(
            move || {
                let command = Command::CreateLinkPackage {
                    recipient: recipient.get_untracked().trim().to_owned(),
                };
                ui.ask(command, move |reply| {
                    if let Reply::LinkPackage {
                        media,
                        name,
                        fingerprint,
                    } = reply
                    {
                        made.try_set(Some(fingerprint));
                        save_reply(ui, Reply::File { media, name });
                    }
                });
            },
            (
                text_area(ui.t(|t| t.device_link_recipient), recipient),
                submit(ui.t(|t| t.device_link_make), busy),
            ),
        ),
        move || {
            made.get().map(|digits| {
                (
                    p().child(ui.t(|t| t.device_link_show)),
                    digits_view(&digits),
                )
            })
        },
    )
        .into_any()
}

/// On a new installation: shows the temporary recipient, then takes the package.
pub fn link_this_device() -> AnyView {
    let ui = ui();
    let recipient = RwSignal::new(None::<String>);
    let received = RwSignal::new(None::<(UploadId, String)>);
    div()
        .child(move || match recipient.get() {
            None => (
                p().class("hint").child(ui.t(|t| t.new_install_only)),
                text_button(Tone::Plain, ui.t(|t| t.device_link_new), move || {
                    ui.ask(Command::BeginDeviceLink, move |reply| {
                        if let Reply::LinkRecipient(text) = reply {
                            recipient.try_set(Some(text));
                        }
                    });
                }),
            )
                .into_any(),
            Some(text) => {
                let copied = text.clone();
                (
                    p().child(ui.t(|t| t.device_link_step1)),
                    p().class("address").child(text),
                    text_button(Tone::Plain, ui.t(|t| t.copy), move || copy(ui, &copied)),
                    p().child(ui.t(|t| t.device_link_step2)),
                    file_button(ui.t(|t| t.attach), "", move |file| {
                        ui.spawn(async move {
                            received.try_set(None);
                            match inspect_package(ui, file).await {
                                Ok(found) => drop(received.try_set(Some(found))),
                                Err(error) => ui.fail(&error),
                            }
                        });
                    }),
                    move || {
                        received.get().map(|(package, fingerprint)| {
                            div().class("notice danger").child((
                                p().child(ui.t(|t| t.device_link_compare)),
                                digits_view(&fingerprint),
                                text_button(
                                    Tone::Primary,
                                    ui.t(|t| t.device_link_finish),
                                    move || {
                                        ui.act(Command::FinishDeviceLink {
                                            package: package.clone(),
                                            fingerprint: fingerprint.clone(),
                                        });
                                    },
                                ),
                                text_button(Tone::Plain, ui.t(|t| t.cancel), move || {
                                    received.set(None);
                                }),
                            ))
                        })
                    },
                )
                    .into_any()
            }
        })
        .into_any()
}

async fn inspect_package(ui: Ui, file: web_sys::File) -> Result<(UploadId, String), ApiError> {
    let package = api::upload(ui, file, true).await?.id;
    let command = Command::InspectLinkPackage {
        package: package.clone(),
    };
    match api::send(ui, command).await? {
        Reply::LinkFingerprint(fingerprint) => Ok((package, fingerprint)),
        _ => Err(ErrorCode::Internal.into()),
    }
}

fn backup() -> AnyView {
    let ui = ui();
    let (value, again) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let import_passphrase = RwSignal::new(String::new());
    let file = RwSignal::new(None::<(UploadId, String)>);
    let summary = RwSignal::new(None::<BackupSummary>);
    let busy = RwSignal::new(false);
    let keep_devices = RwSignal::new(false);
    on_cleanup(move || import_passphrase.set(String::new()));
    (
        h3().child(ui.t(|t| t.backup_export)),
        p().child(ui.t(|t| t.backup_contents)),
        form_view(
            move || {
                if value.get_untracked() != again.get_untracked() {
                    ui.toast(ui.texts().passphrase_mismatch, true);
                    return;
                }
                let command = Command::ExportBackup {
                    passphrase: value.get_untracked().into(),
                };
                ui.ask(command, move |reply| save_reply(ui, reply));
            },
            (
                new_passphrase(value, again),
                submit(ui.t(|t| t.backup_export), busy),
            ),
        ),
        h3().child(ui.t(|t| t.backup_import)),
        p().class("hint").child(ui.t(|t| t.new_install_only)),
        form_view(
            move || {
                let Some((id, _)) = file.get_untracked() else {
                    return;
                };
                let command = Command::InspectBackup {
                    file: id,
                    passphrase: import_passphrase.get_untracked().into(),
                };
                ui.ask(command, move |reply| {
                    if let Reply::Backup(found) = reply {
                        summary.try_set(Some(found));
                    }
                });
            },
            (
                div().class("row").child((
                    file_button(ui.t(|t| t.backup_file), "", move |chosen| {
                        summary.set(None);
                        let name = chosen.name();
                        ui.spawn(async move {
                            match api::upload(ui, chosen, true).await {
                                Ok(receipt) => drop(file.try_set(Some((receipt.id, name)))),
                                Err(error) => ui.fail(&error),
                            }
                        });
                    }),
                    move || file.get().map(|(_, name)| name_view(&name)),
                )),
                field(ui.t(|t| t.backup_passphrase), "password", import_passphrase),
                submit(ui.t(|t| t.backup_inspect), busy),
            ),
        ),
        move || {
            summary.get().map(|found| {
                div().class("notice").child((
                    p().child((
                        name_view(&found.account),
                        " · ",
                        date_time(ui, found.created_at),
                        " · ",
                        move || fill(ui.texts().backup_summary, found.messages),
                    )),
                    p().child(move || {
                        let t = ui.texts();
                        match found.signature {
                            BackupSignature::Valid => t.backup_valid,
                            BackupSignature::KeyUnknown => t.backup_unknown_key,
                        }
                    }),
                    toggle(
                        ui.t(|t| t.backup_keep_devices),
                        move || keep_devices.get(),
                        move |on| keep_devices.set(on),
                    ),
                    p().class("hint")
                        .child(ui.t(|t| t.backup_keep_devices_hint)),
                    text_button(Tone::Primary, ui.t(|t| t.backup_import), move || {
                        let Some((id, _)) = file.get_untracked() else {
                            return;
                        };
                        let command = Command::ImportBackup {
                            file: id,
                            passphrase: import_passphrase.get_untracked().into(),
                            keep_devices: keep_devices.get_untracked(),
                        };
                        ui.ask(command, move |_| ui.toast(ui.texts().done, false));
                    }),
                ))
            })
        },
    )
        .into_any()
}

fn about() -> AnyView {
    let ui = ui();
    let version = move || {
        ui.status
            .with(|s| s.as_ref().map(|s| s.version.clone()))
            .unwrap_or_default()
    };
    (
        h3().child((APP_NAME, " ", version)),
        p().child(ui.t(|t| t.unofficial)),
        limits_list(),
        a().href(SOURCE_URL)
            .target("_blank")
            .rel("noopener noreferrer")
            .child(ui.t(|t| t.source_code)),
    )
        .into_any()
}
