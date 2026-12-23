//! Browser interface of TSStoat.
#![forbid(unsafe_code)]

mod account;
mod api;
mod chat;
mod composer;
#[cfg(test)]
mod contrast;
mod dialogs;
mod draft;
mod gate;
mod i18n;
mod manage;
mod markdown;
mod network;
mod notify;
mod rich;
mod security;
mod settings;
mod shell;
mod state;
mod text;
mod widgets;

use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use state::{Link, Ui};

pub fn start() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(root);
}

fn root() -> AnyView {
    let ui = Ui::new();
    provide_context(ui);

    Effect::new(move |_| {
        let (theme, glass, french) = ui.settings.with(|s| {
            (
                settings::theme_key(s.theme),
                if s.glass { "on" } else { "off" },
                s.locale == tss_ipc::Locale::Fr,
            )
        });
        if let Some(html) = document().document_element() {
            let _ = html.set_attribute("data-theme", theme);
            let _ = html.set_attribute("data-glass", glass);
            let _ = html.set_attribute("lang", if french { "fr" } else { "en" });
        }
    });
    Effect::new(move |_| {
        let mentions = ui.channels.with(|all| {
            all.values()
                .map(|c| c.mentions.max(u32::from(c.unread && c.server.is_none())))
                .sum::<u32>()
        });
        document().set_title(&match mentions {
            0 => tss_ipc::APP_SHORT_NAME.to_owned(),
            n => format!("({n}) {}", tss_ipc::APP_SHORT_NAME),
        });
    });

    window_event_listener(ev::pointerdown, move |_| ui.user_is_active());
    window_event_listener(ev::wheel, move |_| ui.user_is_active());
    window_event_listener(ev::keydown, move |event| {
        ui.user_is_active();
        composer::focus_on_typing(&event);
    });

    spawn_local(async move {
        if api::open_session().await {
            api::follow_events(ui);
        } else {
            ui.link.set(Link::NoSession);
        }
    });
    shell::app()
}
