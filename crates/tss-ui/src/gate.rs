//! Screens before the conversations: access, vault, account.
use crate::api;
use crate::i18n::fill;
use crate::network::RouteForm;
use crate::state::{Link, Ui, ui};
use crate::widgets::*;
use gloo_timers::future::TimeoutFuture;
use leptos::html::*;
use leptos::prelude::*;
use leptos::task::spawn_local;
use tss_ipc::*;

pub fn card(content: impl IntoView + 'static) -> AnyView {
    let ui = ui();
    leptos::html::main()
        .class("gate")
        .child((
            div().class("card").child(content.into_any()),
            p().class("hint").child(ui.t(|t| t.unofficial)),
        ))
        .into_any()
}

pub fn no_link() -> AnyView {
    let ui = ui();
    card(move || match ui.link.get() {
        Link::NoSession => (
            h1().child(ui.t(|t| t.no_session_title)),
            p().child(ui.t(|t| t.no_session_body)),
        )
            .into_any(),
        _ => p().role("status").child(ui.t(|t| t.loading)).into_any(),
    })
}

/// Shows the error of the last try next to the form.
pub fn error_line(error: RwSignal<Option<String>>) -> AnyView {
    p().class("form-error")
        .role("alert")
        .child(move || error.get())
        .into_any()
}

pub fn limits_list() -> AnyView {
    let ui = ui();
    ul().class("limits")
        .child((
            li().child(ui.t(|t| t.limit_custom_client)),
            li().child(ui.t(|t| t.limit_metadata)),
            li().child(ui.t(|t| t.limit_tofu)),
            li().child(ui.t(|t| t.limit_machine)),
            li().child(ui.t(|t| t.limit_clear)),
            li().child(ui.t(|t| t.limit_audit)),
        ))
        .into_any()
}

pub fn first_launch() -> AnyView {
    let ui = ui();
    let read = RwSignal::new(false);
    card(move || {
        if read.get() {
            create_vault()
        } else {
            (
                h1().child(ui.t(|t| t.welcome)),
                p().child(ui.t(|t| t.welcome_intro)),
                limits_list(),
                text_button(Tone::Primary, ui.t(|t| t.understood), move || {
                    read.set(true);
                }),
            )
                .into_any()
        }
    })
}

/// New passphrase, typed twice, with an estimate of its strength.
pub fn new_passphrase(value: RwSignal<String>, again: RwSignal<String>) -> AnyView {
    let ui = ui();
    let strength = RwSignal::new(None::<PassphraseStrength>);
    let generated = RwSignal::new(None::<String>);
    let round = StoredValue::new(0u32);
    Effect::new(move |_| {
        let passphrase = value.get();
        let this = round
            .try_update_value(|n| {
                *n += 1;
                *n
            })
            .unwrap_or_default();
        if passphrase.is_empty() {
            strength.set(None);
            return;
        }
        spawn_local(async move {
            // One question after a pause, not one per key.
            TimeoutFuture::new(250).await;
            if round.try_get_value() != Some(this) {
                return;
            }
            let command = Command::EstimatePassphrase {
                passphrase: passphrase.into(),
            };
            if let Ok(Reply::Strength(result)) = api::send(ui, command).await {
                strength.try_set(Some(result));
            }
        });
    });
    on_cleanup(move || {
        value.set(String::new());
        again.set(String::new());
    });
    div()
        .class("form")
        .child((
            field(ui.t(|t| t.passphrase), "password", value),
            p().class("hint").role("status").child(move || {
                let t = ui.texts();
                match strength.get() {
                    None => t.passphrase_minimum.to_owned(),
                    Some(s) if s.acceptable => fill(t.strength_ok, s.bits),
                    Some(s) => fill(t.strength_weak, s.bits),
                }
            }),
            field(ui.t(|t| t.passphrase_again), "password", again),
            text_button(Tone::Plain, ui.t(|t| t.passphrase_generate), move || {
                ui.ask(Command::GeneratePassphrase, move |reply| {
                    if let Reply::Passphrase(new) = reply {
                        value.set(new.expose().to_owned());
                        again.set(String::new());
                        generated.set(Some(new.expose().to_owned()));
                    }
                });
            }),
            move || {
                generated.get().map(|text| {
                    div().class("generated").child((
                        p().child(ui.t(|t| t.passphrase_generated)),
                        code().child(text),
                    ))
                })
            },
        ))
        .into_any()
}

fn create_vault() -> AnyView {
    let ui = ui();
    let (value, again) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (error, busy) = (RwSignal::new(None), RwSignal::new(false));
    let submit_form = move || {
        if value.get_untracked() != again.get_untracked() {
            error.set(Some(ui.texts().passphrase_mismatch.to_owned()));
            return;
        }
        let command = Command::CreateVault {
            passphrase: value.get_untracked().into(),
        };
        run(ui, command, error, busy);
    };
    (
        h1().child(ui.t(|t| t.vault_title)),
        p().child(ui.t(|t| t.vault_intro)),
        form_view(
            submit_form,
            (
                new_passphrase(value, again),
                error_line(error),
                submit(ui.t(|t| t.create_vault), busy),
            ),
        ),
    )
        .into_any()
}

/// Runs a command of a form. The new phase arrives as an event.
fn run(ui: Ui, command: Command, error: RwSignal<Option<String>>, busy: RwSignal<bool>) {
    busy.set(true);
    error.set(None);
    spawn_local(async move {
        let result = api::send(ui, command).await;
        busy.try_set(false);
        if let Err(problem) = result {
            error.try_set(Some(ui.error_text(&problem)));
        }
    });
}

pub fn locked() -> AnyView {
    let ui = ui();
    let value = RwSignal::new(String::new());
    let (error, busy) = (RwSignal::new(None), RwSignal::new(false));
    let submit_form = move || {
        let command = Command::Unlock {
            passphrase: value.get_untracked().into(),
        };
        value.set(String::new());
        run(ui, command, error, busy);
    };
    card((
        h1().child(ui.t(|t| t.unlock_title)),
        form_view(
            submit_form,
            (
                field(ui.t(|t| t.passphrase), "password", value),
                error_line(error),
                submit(
                    move || {
                        let t = ui.texts();
                        if busy.get() { t.unlocking } else { t.unlock }
                    },
                    busy,
                ),
            ),
        ),
    ))
}

pub fn logged_out() -> AnyView {
    let ui = ui();
    let instance = RwSignal::new(ui.status.with_untracked(|s| {
        s.as_ref()
            .map(|s| s.default_instance.clone())
            .unwrap_or_default()
    }));
    let (email, password) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let token = RwSignal::new(String::new());
    let with_token = RwSignal::new(false);
    let mfa = RwSignal::new(None::<(MfaTicketRef, Vec<MfaMethod>)>);
    let (error, busy) = (RwSignal::new(None::<String>), RwSignal::new(false));
    let route = RouteForm::new(ui);

    let submit_form = move || {
        let command = if with_token.get_untracked() {
            Command::ImportToken {
                instance: instance.get_untracked(),
                token: token.get_untracked().into(),
            }
        } else {
            Command::Login {
                instance: instance.get_untracked(),
                email: email.get_untracked(),
                password: password.get_untracked().into(),
            }
        };
        password.set(String::new());
        token.set(String::new());
        busy.set(true);
        error.set(None);
        // The route on the screen comes first, always: another page can have changed it.
        let proxy = route.value();
        spawn_local(async move {
            let result = match route.apply(ui, proxy).await {
                Ok(()) => api::send(ui, command).await,
                Err(text) => {
                    busy.try_set(false);
                    error.try_set(Some(text));
                    return;
                }
            };
            busy.try_set(false);
            match result {
                Ok(Reply::Login(LoginOutcome::Mfa { ticket, methods })) => {
                    mfa.try_set(Some((ticket, methods)));
                }
                Ok(_) => {}
                Err(problem) => {
                    error.try_set(Some(ui.error_text(&problem)));
                }
            }
        });
    };

    // The form shows all at once: a late route would move the fields under the mouse.
    let known = Memo::new(move |_| ui.proxy.with(Option::is_some));
    card(move || {
        if !known.get() {
            return p().role("status").child(ui.t(|t| t.loading)).into_any();
        }
        if let Some((ticket, methods)) = mfa.get() {
            return mfa_form(ticket, methods, mfa);
        }
        let by_token = with_token.get();
        (
            h1().child(ui.t(|t| t.login_title)),
            p().class("hint").child(ui.t(|t| t.login_no_signup)),
            form_view(
                submit_form,
                (
                    route.view(ui),
                    field(ui.t(|t| t.instance), "url", instance),
                    if by_token {
                        field(ui.t(|t| t.token), "password", token)
                    } else {
                        (
                            field(ui.t(|t| t.email), "email", email),
                            field(ui.t(|t| t.password), "password", password),
                        )
                            .into_any()
                    },
                    error_line(error),
                    submit(ui.t(|t| t.login), busy),
                    text_button(
                        Tone::Plain,
                        move || {
                            let t = ui.texts();
                            if by_token {
                                t.login_with_password
                            } else {
                                t.login_with_token
                            }
                        },
                        move || with_token.update(|v| *v = !*v),
                    ),
                ),
            ),
            div().class("row").child((
                text_button(Tone::Plain, ui.t(|t| t.lock), move || {
                    ui.act(Command::Lock);
                }),
                move || {
                    ui.has(Feature::Devices)
                        .then(crate::settings::link_this_device)
                },
            )),
        )
            .into_any()
    })
}

fn mfa_form(
    ticket: MfaTicketRef,
    methods: Vec<MfaMethod>,
    back: RwSignal<Option<(MfaTicketRef, Vec<MfaMethod>)>>,
) -> AnyView {
    let ui = ui();
    let method = RwSignal::new(methods.first().copied().unwrap_or(MfaMethod::Totp));
    let code = RwSignal::new(String::new());
    let (error, busy) = (RwSignal::new(None), RwSignal::new(false));
    (
        h1().child(ui.t(|t| t.mfa_title)),
        form_view(
            move || {
                let command = Command::LoginMfa {
                    ticket: ticket.clone(),
                    method: method.get_untracked(),
                    code: code.get_untracked().into(),
                };
                code.set(String::new());
                run(ui, command, error, busy);
            },
            (
                proof_fields(methods, method, code),
                error_line(error),
                submit(ui.t(|t| t.login), busy),
                text_button(Tone::Plain, ui.t(|t| t.back), move || back.set(None)),
            ),
        ),
    )
        .into_any()
}

/// Choice of a proof of identity for Stoat, and its secret.
pub fn proof_fields(
    methods: Vec<MfaMethod>,
    method: RwSignal<MfaMethod>,
    code: RwSignal<String>,
) -> AnyView {
    let ui = ui();
    let key = |method| match method {
        MfaMethod::Totp => "totp",
        MfaMethod::Recovery => "recovery",
        MfaMethod::Password => "password",
    };
    let text = move |method| {
        let t = ui.texts();
        match method {
            MfaMethod::Totp => t.mfa_totp,
            MfaMethod::Recovery => t.mfa_recovery,
            MfaMethod::Password => t.password,
        }
    };
    let options = methods.clone();
    on_cleanup(move || drop(code.try_set(String::new())));
    // A list with one choice asks nothing.
    let several = methods.len() > 1;
    let list = move || {
        choice(
            ui.t(|t| t.mfa_method),
            move || {
                options
                    .iter()
                    .map(|m| (key(*m).to_owned(), text(*m).to_owned()))
                    .collect()
            },
            move || key(method.get()).to_owned(),
            move |value| {
                if let Some(found) = methods.iter().find(|m| key(**m) == value) {
                    method.set(*found);
                    code.set(String::new());
                }
            },
        )
    };
    (
        several.then(list),
        field(move || text(method.get()), "password", code),
    )
        .into_any()
}
