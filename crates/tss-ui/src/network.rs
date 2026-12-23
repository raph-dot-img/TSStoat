//! Route of the traffic: direct, Tor or another proxy.
use crate::api;
use crate::state::{Ui, ui};
use crate::widgets::*;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;

/// The choice on the screen. The program knows it only after [`RouteForm::apply`].
#[derive(Clone, Copy)]
pub struct RouteForm {
    kind: RwSignal<&'static str>,
    address: RwSignal<String>,
}

const DIRECT: &str = "direct";
const TOR: &str = "tor";
const SOCKS5: &str = "socks5";

impl RouteForm {
    /// Shows the route of the program as soon as it is known.
    pub fn new(ui: Ui) -> Self {
        let form = Self {
            kind: RwSignal::new(DIRECT),
            address: RwSignal::new(Proxy::TOR.to_owned()),
        };
        Effect::new(move |_| {
            let (kind, address) = match ui.proxy.get() {
                None | Some(Proxy::Direct) => (DIRECT, Proxy::TOR.to_owned()),
                Some(Proxy::Tor { address }) => (TOR, address),
                Some(Proxy::Socks5 { address }) => (SOCKS5, address),
            };
            form.kind.set(kind);
            form.address.set(address);
        });
        form
    }

    pub fn value(self) -> Proxy {
        let address = self.address.get_untracked().trim().to_owned();
        match self.kind.get_untracked() {
            TOR => Proxy::Tor { address },
            SOCKS5 => Proxy::Socks5 { address },
            _ => Proxy::Direct,
        }
    }

    /// Gives the route to the program. After an error, the caller must not connect.
    pub async fn apply(self, ui: Ui, proxy: Proxy) -> Result<(), String> {
        // The form does not show the real route yet, so it must not replace it.
        if ui.proxy.with_untracked(Option::is_none) {
            return Err(ui.error_text(&ErrorCode::Conflict.into()));
        }
        match api::send(ui, Command::SetProxy(proxy.clone())).await {
            Ok(_) => {
                ui.proxy.set(Some(proxy));
                Ok(())
            }
            Err(error) if error.code == ErrorCode::BadRequest => {
                Err(ui.texts().route_bad_address.to_owned())
            }
            Err(error) => Err(ui.error_text(&error)),
        }
    }

    pub fn view(self, ui: Ui) -> AnyView {
        // Hidden until it is true.
        let known = Memo::new(move |_| ui.proxy.with(Option::is_some));
        (move || known.get().then(|| self.fields(ui))).into_any()
    }

    fn fields(self, ui: Ui) -> AnyView {
        let Self { kind, address } = self;
        (
            choice(
                ui.t(|t| t.route),
                move || {
                    let t = ui.texts();
                    [
                        (DIRECT, t.route_direct),
                        (TOR, t.route_tor),
                        (SOCKS5, t.route_socks5),
                    ]
                    .map(|(key, text)| (key.to_owned(), text.to_owned()))
                    .into()
                },
                move || kind.get().to_owned(),
                move |value| {
                    kind.set(match value.as_str() {
                        TOR => TOR,
                        SOCKS5 => SOCKS5,
                        _ => DIRECT,
                    });
                },
            ),
            move || {
                (kind.get() != DIRECT).then(|| field(ui.t(|t| t.route_address), "text", address))
            },
            p().class("hint").child(move || {
                let t = ui.texts();
                match kind.get() {
                    TOR => t.route_tor_hint,
                    SOCKS5 => t.route_socks5_hint,
                    _ => t.route_direct_hint,
                }
            }),
            move || {
                (kind.get() != DIRECT).then(|| p().class("hint").child(ui.t(|t| t.route_closed)))
            },
        )
            .into_any()
    }
}

/// Page of the settings.
pub fn settings() -> AnyView {
    let ui = ui();
    let form = RouteForm::new(ui);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    form_view(
        move || {
            let proxy = form.value();
            busy.set(true);
            error.set(None);
            // A real change locks the vault, and the page empties itself.
            leptos::task::spawn_local(async move {
                let result = form.apply(ui, proxy).await;
                busy.try_set(false);
                match result {
                    Ok(()) => ui.toast(ui.texts().done, false),
                    Err(text) => drop(error.try_set(Some(text))),
                }
            });
        },
        (
            form.view(ui),
            p().class("hint").child(ui.t(|t| t.route_locks)),
            crate::gate::error_line(error),
            submit(ui.t(|t| t.save), busy),
        ),
    )
}
