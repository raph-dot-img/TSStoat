//! Notification rules in the shared settings of the account, in the format of
//! the official client. Stoat can read them.
use serde_json::{Map, Value, json};
use tss_ipc::{Mute, NotificationLevel, NotificationRule, NotificationRules, NotificationTarget};

/// Name of these rules in the shared settings.
pub const KEY: &str = "notifications";

/// Reads the rules. Damaged entries have no effect.
#[must_use]
pub fn read(text: &str) -> NotificationRules {
    let all = serde_json::from_str(text).unwrap_or(Value::Null);
    let mut rules = NotificationRules::default();
    for (id, rule) in entries(&all, "server") {
        if let Some(id) = tss_ipc::ServerId::new(id) {
            rules.servers.insert(id, rule);
        }
    }
    for (id, rule) in entries(&all, "channel") {
        if let Some(id) = tss_ipc::ChannelId::new(id) {
            rules.channels.insert(id, rule);
        }
    }
    rules
}

/// Changes one rule, and keeps the rest as it is, even what this version does
/// not know. `None` if the text is not an object: a write would destroy it.
#[must_use]
pub fn change(
    text: Option<&str>,
    target: &NotificationTarget,
    rule: NotificationRule,
) -> Option<String> {
    let mut all: Map<String, Value> = match text {
        Some(text) => serde_json::from_str(text).ok()?,
        None => Map::new(),
    };
    let (kind, id) = match target {
        NotificationTarget::Server(id) => ("server", id.as_str()),
        NotificationTarget::Channel(id) => ("channel", id.as_str()),
    };
    let level = rule.level.map(|level| {
        json!(match level {
            NotificationLevel::All => "all",
            NotificationLevel::Mention => "mention",
            NotificationLevel::None => "none",
        })
    });
    let mute = rule.mute.map(|mute| match mute.until {
        Some(until) => json!({ "until": until }),
        None => json!({}),
    });
    for (name, value) in [(kind.to_owned(), level), (format!("{kind}_mutes"), mute)] {
        let table = all.entry(name).or_insert_with(|| json!({}));
        if !table.is_object() {
            *table = json!({});
        }
        if let Some(table) = table.as_object_mut() {
            match value {
                Some(value) => drop(table.insert(id.to_owned(), value)),
                None => drop(table.remove(id)),
            }
        }
    }
    serde_json::to_string(&all).ok()
}

fn entries<'a>(all: &'a Value, kind: &str) -> Vec<(&'a str, NotificationRule)> {
    let table = |name: &str| all.get(name).and_then(Value::as_object);
    let (levels, mutes) = (table(kind), table(&format!("{kind}_mutes")));
    let mut found: Vec<(&str, NotificationRule)> = Vec::new();
    for (id, value) in levels.into_iter().flatten() {
        let mut rule = NotificationRule::default();
        match value.as_str() {
            Some("all") => rule.level = Some(NotificationLevel::All),
            Some("mention") => rule.level = Some(NotificationLevel::Mention),
            Some("none") => rule.level = Some(NotificationLevel::None),
            // Older versions of the official client wrote a silence here.
            Some("muted") => rule.mute = Some(Mute { until: None }),
            _ => continue,
        }
        found.push((id, rule));
    }
    for (id, value) in mutes.into_iter().flatten() {
        let until = match value.get("until") {
            None if value.is_object() => None,
            Some(until) if until.is_i64() => until.as_i64(),
            _ => continue,
        };
        let mute = Some(Mute { until });
        match found.iter_mut().find(|(known, _)| known == id) {
            Some((_, rule)) => rule.mute = mute,
            None => found.push((id, NotificationRule { level: None, mute })),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tss_ipc::{ChannelId, ServerId};

    const A: &str = "01HZX2N8R7Q8Z3V8T0WJ2M4K5P";
    const B: &str = "01HZX2N8R7Q8Z3V8T0WJ2M4K5Q";

    #[test]
    fn the_format_of_the_official_client_is_read() {
        let rules = read(&format!(
            r#"{{"server":{{"{A}":"all","{B}":"muted"}},"channel":{{"{A}":"none","{B}":"loud"}},
                "server_mutes":{{"{A}":{{"until":5}}}},"channel_mutes":{{"{B}":{{}},"{A}":7}}}}"#
        ));
        let server = |id| rules.servers[&ServerId::new(id).unwrap()];
        let channel = |id| rules.channels[&ChannelId::new(id).unwrap()];
        assert_eq!(server(A).level, Some(NotificationLevel::All));
        assert_eq!(server(A).mute, Some(Mute { until: Some(5) }));
        assert_eq!(server(B).mute, Some(Mute { until: None }));
        assert_eq!(channel(A).level, Some(NotificationLevel::None));
        assert_eq!(channel(A).mute, None);
        assert_eq!(channel(B).level, None);
        assert_eq!(channel(B).mute, Some(Mute { until: None }));
    }

    #[test]
    fn a_change_keeps_the_rest() {
        let old = format!(r#"{{"server":{{"{B}":"none"}},"channel":{{"{A}":"all"}},"later":[1]}}"#);
        let target = NotificationTarget::Channel(ChannelId::new(A).unwrap());
        let rule = NotificationRule {
            level: None,
            mute: Some(Mute { until: Some(9) }),
        };
        let new = change(Some(&old), &target, rule).unwrap();
        let value: Value = serde_json::from_str(&new).unwrap();
        assert_eq!(
            value,
            json!({ "server": { B: "none" }, "channel": {}, "channel_mutes": { A: { "until": 9 } }, "later": [1] })
        );
        // A text that we cannot read stays on Stoat.
        assert_eq!(change(Some("[]"), &target, rule), None);
        assert!(change(None, &target, rule).is_some());
    }

    proptest! {
        #[test]
        fn what_is_written_is_read(
            level in prop::option::of(prop::sample::select(vec![
                NotificationLevel::All, NotificationLevel::Mention, NotificationLevel::None,
            ])),
            mute in prop::option::of(prop::option::of(any::<i64>())),
            server in any::<bool>(),
            noise in ".{0,60}",
        ) {
            let _ = read(&noise);
            let target = if server {
                NotificationTarget::Server(ServerId::new(A).unwrap())
            } else {
                NotificationTarget::Channel(ChannelId::new(A).unwrap())
            };
            let rule = NotificationRule { level, mute: mute.map(|until| Mute { until }) };
            let text = change(None, &target, rule).unwrap();
            prop_assert_eq!(read(&text).get(&target), rule);
        }
    }
}
