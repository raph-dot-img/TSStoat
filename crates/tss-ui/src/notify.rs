//! Notification rules of a server or of a channel.
use crate::api;
use crate::i18n::fill;
use crate::state::ui;
use crate::widgets::*;
use leptos::html::*;
use leptos::prelude::*;
use tss_ipc::*;

const HOUR_MS: TimestampMs = 3_600_000;
const SILENCES: [(&str, TimestampMs); 3] = [
    ("hour", HOUR_MS),
    ("day", 24 * HOUR_MS),
    ("week", 7 * 24 * HOUR_MS),
];

pub fn now() -> TimestampMs {
    js_sys::Date::now() as TimestampMs
}

pub fn rule_editor(target: NotificationTarget) -> AnyView {
    let ui = ui();
    if !untrack(|| ui.has(Feature::Notifications)) {
        return ().into_any();
    }
    let rule = Memo::new({
        let target = target.clone();
        move |_| ui.rules.with(|rules| rules.get(&target))
    });
    // A silence that is over is the same as no silence.
    let mute = move || rule.get().mute.filter(|mute| mute.is_active(now()));
    let target = StoredValue::new(target);
    let save = move |rule| {
        // A second choice can come before the answer to the first one, and must
        // not undo it.
        let old = ui.rules.get_untracked();
        let target = target.get_value();
        ui.rules.update(|rules| rules.set(&target, rule));
        ui.spawn(async move {
            let command = Command::SetNotificationRule { target, rule };
            if let Err(error) = api::send(ui, command).await {
                ui.rules.set(old);
                ui.refused(&error);
            }
        });
    };
    section()
        .child((
            h3().child(ui.t(|t| t.notifications)),
            choice(
                ui.t(|t| t.notify_when),
                move || {
                    let t = ui.texts();
                    [
                        ("default", t.notify_default),
                        ("all", t.notify_all),
                        ("mention", t.notify_mention),
                        ("none", t.notify_none),
                    ]
                    .map(|(key, text)| (key.to_owned(), text.to_owned()))
                    .into()
                },
                move || {
                    match rule.get().level {
                        None => "default",
                        Some(NotificationLevel::All) => "all",
                        Some(NotificationLevel::Mention) => "mention",
                        Some(NotificationLevel::None) => "none",
                    }
                    .to_owned()
                },
                move |value| {
                    let level = match value.as_str() {
                        "all" => Some(NotificationLevel::All),
                        "mention" => Some(NotificationLevel::Mention),
                        "none" => Some(NotificationLevel::None),
                        _ => None,
                    };
                    save(NotificationRule {
                        level,
                        mute: untrack(mute),
                    });
                },
            ),
            choice(
                ui.t(|t| t.notify_silence),
                move || {
                    let t = ui.texts();
                    let mut all = vec![
                        ("off".to_owned(), t.timer_off.to_owned()),
                        ("hour".to_owned(), t.hour.to_owned()),
                        ("day".to_owned(), t.day.to_owned()),
                        ("week".to_owned(), t.week.to_owned()),
                        ("forever".to_owned(), t.notify_silence_forever.to_owned()),
                    ];
                    if let Some(until) = mute().and_then(|mute| mute.until) {
                        let text = fill(t.notify_silence_until, date_time(ui, until));
                        all.push(("current".to_owned(), text));
                    }
                    all
                },
                move || {
                    match mute() {
                        None => "off",
                        Some(Mute { until: None }) => "forever",
                        Some(_) => "current",
                    }
                    .to_owned()
                },
                move |value| {
                    let length = SILENCES.iter().find(|(key, _)| *key == value);
                    let mute = match (value.as_str(), length) {
                        (_, Some((_, length))) => Some(Mute {
                            until: Some(now() + length),
                        }),
                        ("forever", _) => Some(Mute { until: None }),
                        ("current", _) => return,
                        _ => None,
                    };
                    save(NotificationRule {
                        level: rule.get_untracked().level,
                        mute,
                    });
                },
            ),
            p().class("hint").child(ui.t(|t| t.notify_shared)),
        ))
        .into_any()
}
