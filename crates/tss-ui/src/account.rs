//! Name, e-mail, password and second factor of the Stoat account.
use crate::api;
use crate::gate::proof_fields;
use crate::i18n::Texts;
use crate::security::qr;
use crate::state::{Ui, ui};
use crate::widgets::*;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;

type Label = fn(&'static Texts) -> &'static str;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Username,
    Email,
    Password,
    TotpOn,
    TotpOff,
    ShowCodes,
    RenewCodes,
}

/// What the tab shows. Closing the tab drops it, with the secrets inside.
#[derive(Clone, Copy)]
struct Page {
    ui: Ui,
    account: RwSignal<Option<AccountView>>,
    form: RwSignal<Option<Form>>,
    setup: RwSignal<Option<TotpSetup>>,
    codes: RwSignal<Option<Shown>>,
    /// An order is running. It cannot be cancelled, so nothing else starts.
    busy: RwSignal<bool>,
}

#[derive(Clone)]
struct Shown {
    codes: Vec<SecretInput>,
    /// They replace codes that the user has on paper.
    renewed: bool,
}

impl Page {
    fn load(self) {
        self.ui.ask(Command::GetAccount, move |reply| {
            if let Reply::Account(found) = reply {
                // The open form asks for the proofs of before.
                let before = self.account.try_get_untracked().flatten();
                if before.is_some_and(|before| before.methods != found.methods) {
                    self.form.try_set(None);
                }
                self.account.try_set(Some(found));
            }
        });
    }

    fn open(self, form: Form) {
        self.setup.set(None);
        self.codes.set(None);
        self.form.set(Some(form));
    }

    /// Keeps the form on a refusal, so that the user corrects one field only.
    fn send(
        self,
        command: Command,
        then: impl FnOnce(Reply) + 'static,
        refused: impl FnOnce(ErrorCode) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.ui.spawn(async move {
            let result = api::send(self.ui, command).await;
            self.busy.try_set(false);
            match result {
                Ok(reply) => then(reply),
                Err(error) => {
                    self.ui.refused(&error);
                    refused(error.code);
                    // The page can be late, or the change can be done.
                    if matches!(
                        error.code,
                        ErrorCode::AnswerLost | ErrorCode::Conflict | ErrorCode::InvalidMfaCode
                    ) && !self.account.is_disposed()
                    {
                        self.load();
                    }
                }
            }
        });
    }

    fn finish(self, text: Label) {
        self.ui.toast(text(self.ui.texts()), false);
        self.form.try_set(None);
        self.setup.try_set(None);
        self.load();
    }
}

pub fn tab() -> AnyView {
    let page = Page {
        ui: ui(),
        account: RwSignal::new(None),
        form: RwSignal::new(None),
        setup: RwSignal::new(None),
        codes: RwSignal::new(None),
        busy: RwSignal::new(false),
    };
    page.load();
    (
        move || page.account.get().map(|account| summary(page, account)),
        move || {
            // Without a subscription: new data must not empty what the user types.
            let form = page.form.get()?;
            let account = page.account.get_untracked()?;
            Some(form_of(page, form, &account))
        },
        move || page.setup.get().map(|setup| totp_setup(page, setup)),
        move || page.codes.get().map(|shown| shown_codes(page, &shown)),
        p().class("hint").child(page.ui.t(|t| t.account_on_site)),
    )
        .into_any()
}

fn summary(page: Page, account: AccountView) -> AnyView {
    let ui = page.ui;
    let edit = move |label: Label, form| {
        text_button(Tone::Plain, ui.t(label), move || page.open(form))
            .disabled(move || page.busy.get())
            .into_any()
    };
    let line = move |label: Label, value: AnyView, buttons: AnyView| {
        li().child((
            span().class("grow").child((ui.t(label), " : ", value)),
            buttons,
        ))
    };
    let name = move || {
        let me = ui.me.get().and_then(|id| ui.user(&id));
        me.map(|me| name_view(&format!("{}#{}", me.username, me.discriminator)))
    };
    let totp = account.totp;
    let state = move || {
        let t = ui.texts();
        if totp { t.totp_is_on } else { t.totp_is_off }
    };
    ul().class("lines")
        .child((
            line(
                |t| t.username,
                name.into_any(),
                edit(|t| t.username_change, Form::Username),
            ),
            line(
                |t| t.email,
                name_view(&account.email).into_any(),
                edit(|t| t.email_change, Form::Email),
            ),
            line(
                |t| t.password,
                "••••••••".into_any(),
                edit(|t| t.password_change, Form::Password),
            ),
            line(
                |t| t.mfa_title,
                state.into_any(),
                if totp {
                    text_button(Tone::Danger, ui.t(|t| t.totp_off), move || {
                        page.open(Form::TotpOff);
                    })
                    .disabled(move || page.busy.get())
                    .into_any()
                } else {
                    edit(|t| t.totp_on, Form::TotpOn)
                },
            ),
            // Without a second factor, Stoat does not accept these codes.
            totp.then(|| {
                li().child((
                    span().class("grow").child(ui.t(|t| t.codes)),
                    edit(|t| t.codes_show, Form::ShowCodes),
                    edit(|t| t.codes_renew, Form::RenewCodes),
                ))
            }),
        ))
        .into_any()
}

fn form_of(page: Page, form: Form, account: &AccountView) -> AnyView {
    let ui = page.ui;
    let methods = account.methods.clone();
    let method = RwSignal::new(methods.first().copied().unwrap_or(MfaMethod::Password));
    let code = RwSignal::new(String::new());
    let (text, password) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    let (new, again) = (RwSignal::new(String::new()), RwSignal::new(String::new()));
    on_cleanup(move || {
        for field in [text, password, new, again] {
            field.try_set(String::new());
        }
    });
    let proof = move || {
        let proof = AccountProof {
            method: method.get_untracked(),
            code: code.get_untracked().into(),
        };
        code.set(String::new());
        proof
    };
    let totp = account.totp;
    // The password is a field of its own in these forms.
    let extra_proof = move || totp.then(proof);
    let extra_fields = {
        let methods = methods.clone();
        move || {
            totp.then(|| {
                (
                    p().child(ui.t(|t| t.account_proof)),
                    proof_fields(methods, method, code),
                )
            })
        }
    };
    let submit_form = move || {
        let command = match form {
            Form::Username => Command::ChangeUsername {
                username: text.get_untracked(),
                password: password.get_untracked().into(),
            },
            Form::Email => Command::ChangeEmail {
                email: text.get_untracked(),
                password: password.get_untracked().into(),
                proof: extra_proof(),
            },
            Form::Password => {
                if new.get_untracked() != again.get_untracked() {
                    ui.toast(ui.texts().password_mismatch, true);
                    return;
                }
                Command::ChangePassword {
                    current: password.get_untracked().into(),
                    new: new.get_untracked().into(),
                    proof: extra_proof(),
                }
            }
            Form::TotpOn => Command::BeginTotp { proof: proof() },
            Form::TotpOff => Command::DisableTotp { proof: proof() },
            Form::ShowCodes => Command::ShowRecoveryCodes { proof: proof() },
            Form::RenewCodes => Command::RenewRecoveryCodes { proof: proof() },
        };
        let recovery = method.get_untracked() == MfaMethod::Recovery;
        let refused = move |code| {
            if form == Form::RenewCodes
                && matches!(code, ErrorCode::AnswerLost | ErrorCode::InstanceRejected)
            {
                ui.keep_notice(ui.texts().codes_lost);
            }
            // Stoat takes the code before it looks at the change.
            if recovery && code != ErrorCode::InvalidMfaCode {
                ui.toast(ui.texts().code_used, true);
            }
        };
        let then = move |reply| match (form, reply) {
            (_, Reply::TotpSetup(setup)) => {
                page.form.try_set(None);
                page.setup.try_set(Some(setup));
            }
            (_, Reply::RecoveryCodes(codes)) => {
                page.form.try_set(None);
                let renewed = form == Form::RenewCodes;
                // The user left. The old codes are dead, and nobody saw the new ones.
                if page.codes.try_set(Some(Shown { codes, renewed })).is_some() && renewed {
                    ui.keep_notice(ui.texts().codes_lost);
                }
            }
            (Form::Email, _) => page.finish(|t| t.email_done),
            (Form::Password, _) => page.finish(|t| t.password_done),
            _ => page.finish(|t| t.done),
        };
        page.send(command, then, refused);
    };
    let title: Label = match form {
        Form::Username => |t| t.username_change,
        Form::Email => |t| t.email_change,
        Form::Password => |t| t.password_change,
        Form::TotpOn => |t| t.totp_on,
        Form::TotpOff => |t| t.totp_off,
        Form::ShowCodes => |t| t.codes_show,
        Form::RenewCodes => |t| t.codes_renew,
    };
    let current = move || field(ui.t(|t| t.password_current), "password", password);
    let hint = move |label: Label| p().class("hint").child(ui.t(label));
    let fields = match form {
        Form::Username => (
            hint(|t| t.username_hint),
            field(ui.t(|t| t.username_new), "text", text),
            current(),
        )
            .into_any(),
        Form::Email => (
            hint(|t| t.email_hint),
            field(ui.t(|t| t.email_new), "email", text),
            current(),
            extra_fields(),
        )
            .into_any(),
        Form::Password => (
            hint(|t| t.password_hint),
            current(),
            field(ui.t(|t| t.password_new), "password", new),
            field(ui.t(|t| t.password_again), "password", again),
            extra_fields(),
        )
            .into_any(),
        Form::TotpOn | Form::TotpOff | Form::ShowCodes | Form::RenewCodes => {
            let text: Label = match form {
                Form::TotpOn => |t| t.totp_on_hint,
                Form::TotpOff => |t| t.totp_off_hint,
                Form::ShowCodes => |t| t.codes_hint,
                _ => |t| t.codes_renew_hint,
            };
            (
                hint(text),
                p().child(ui.t(|t| t.session_proof)),
                proof_fields(methods, method, code),
            )
                .into_any()
        }
    };
    (
        h3().child(ui.t(title)),
        form_view(
            submit_form,
            (
                fields,
                move || (method.get() == MfaMethod::Recovery).then(|| hint(|t| t.code_once)),
                div().class("row").child((
                    submit(ui.t(|t| t.confirm), page.busy),
                    text_button(Tone::Plain, ui.t(|t| t.cancel), move || page.form.set(None))
                        .disabled(move || page.busy.get()),
                )),
            ),
        ),
    )
        .into_any()
}

/// Codes on request. New ones ask for a confirmation, because the old ones are dead.
fn shown_codes(page: Page, shown: &Shown) -> AnyView {
    let ui = page.ui;
    let view = codes_view(ui, &shown.codes);
    if !shown.renewed {
        return view;
    }
    let kept = RwSignal::new(false);
    on_cleanup(move || {
        if kept.try_get_untracked() == Some(false) {
            ui.keep_notice(ui.texts().codes_lost);
        }
    });
    (
        view,
        toggle(
            ui.t(|t| t.codes_saved),
            move || kept.get(),
            move |on| kept.set(on),
        ),
    )
        .into_any()
}

fn codes_view(ui: Ui, codes: &[SecretInput]) -> AnyView {
    let all = codes
        .iter()
        .map(SecretInput::expose)
        .collect::<Vec<_>>()
        .join("\n");
    (
        h3().child(ui.t(|t| t.codes)),
        p().child(ui.t(|t| t.codes_keep)),
        ul().class("lines").child(
            codes
                .iter()
                .map(|text| li().child(code().child(text.expose().to_owned())))
                .collect_view(),
        ),
        text_button(Tone::Plain, ui.t(|t| t.codes_copy), move || copy(ui, &all)),
    )
        .into_any()
}

/// The codes come first: a second factor without them can lock the user out.
fn totp_setup(page: Page, setup: TotpSetup) -> AnyView {
    let ui = page.ui;
    let saved = RwSignal::new(false);
    let typed = RwSignal::new(String::new());
    let TotpSetup {
        secret,
        qr: matrix,
        recovery_codes,
    } = setup;
    (
        codes_view(ui, &recovery_codes),
        toggle(
            ui.t(|t| t.codes_saved),
            move || saved.get(),
            move |on| saved.set(on),
        ),
        move || {
            saved.get().then(|| {
                let copied = secret.clone();
                (
                    h3().child(ui.t(|t| t.totp_app)),
                    p().child(ui.t(|t| t.totp_scan)),
                    qr(ui, &matrix, |t| t.totp_qr),
                    p().class("address").child(secret.expose().to_owned()),
                    text_button(Tone::Plain, ui.t(|t| t.totp_copy), move || {
                        copy(ui, copied.expose());
                    }),
                    form_view(
                        move || {
                            let digits: String = typed
                                .get_untracked()
                                .chars()
                                .filter(|c| !c.is_whitespace())
                                .collect();
                            typed.set(String::new());
                            let command = Command::ConfirmTotp {
                                code: digits.into(),
                            };
                            page.send(command, move |_| page.finish(|t| t.totp_done), |_| {});
                        },
                        (
                            field(ui.t(|t| t.mfa_totp), "text", typed),
                            submit(ui.t(|t| t.totp_finish), page.busy),
                        ),
                    ),
                )
            })
        },
    )
        .into_any()
}
