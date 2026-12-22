//! When a server or a channel can send a system notification. The account keeps
//! these rules on Stoat, for all its clients.
use crate::id::{ChannelId, ServerId};
use crate::view::TimestampMs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLevel {
    All,
    Mention,
    None,
}

/// A silence. Without an end, it stays until the user stops it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mute {
    pub until: Option<TimestampMs>,
}

impl Mute {
    #[must_use]
    pub fn is_active(self, now: TimestampMs) -> bool {
        self.until.is_none_or(|until| until > now)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRule {
    /// `None` follows the server, or else the default of Stoat.
    pub level: Option<NotificationLevel>,
    pub mute: Option<Mute>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationTarget {
    Server(ServerId),
    Channel(ChannelId),
}

/// Only the places that have a rule of their own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRules {
    pub servers: BTreeMap<ServerId, NotificationRule>,
    pub channels: BTreeMap<ChannelId, NotificationRule>,
}

impl NotificationRules {
    #[must_use]
    pub fn get(&self, target: &NotificationTarget) -> NotificationRule {
        match target {
            NotificationTarget::Server(id) => self.servers.get(id),
            NotificationTarget::Channel(id) => self.channels.get(id),
        }
        .copied()
        .unwrap_or_default()
    }

    pub fn set(&mut self, target: &NotificationTarget, rule: NotificationRule) {
        match target {
            NotificationTarget::Server(id) => self.servers.insert(id.clone(), rule),
            NotificationTarget::Channel(id) => self.channels.insert(id.clone(), rule),
        };
    }

    /// Same defaults as the official client: everything in a conversation, and
    /// only the mentions in a server.
    #[must_use]
    pub fn allows(
        &self,
        channel: &ChannelId,
        server: Option<&ServerId>,
        mentioned: bool,
        now: TimestampMs,
    ) -> bool {
        let own = self.channels.get(channel).copied().unwrap_or_default();
        let above = server.map(|id| self.servers.get(id).copied().unwrap_or_default());
        let silent = [Some(own), above]
            .into_iter()
            .flatten()
            .any(|rule| rule.mute.is_some_and(|mute| mute.is_active(now)));
        let default = if above.is_some() {
            NotificationLevel::Mention
        } else {
            NotificationLevel::All
        };
        let level = own
            .level
            .or_else(|| above.and_then(|rule| rule.level))
            .unwrap_or(default);
        !silent
            && match level {
                NotificationLevel::All => true,
                NotificationLevel::Mention => mentioned,
                NotificationLevel::None => false,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_rule_decides_and_a_silence_wins() {
        let channel = ChannelId::new("01HZX2N8R7Q8Z3V8T0WJ2M4K5P").unwrap();
        let server = ServerId::new("01HZX2N8R7Q8Z3V8T0WJ2M4K5Q").unwrap();
        let mut rules = NotificationRules::default();
        let ask = |rules: &NotificationRules, in_server: bool, mentioned| {
            rules.allows(&channel, in_server.then_some(&server), mentioned, 1_000)
        };
        assert!(ask(&rules, false, false));
        assert!(!ask(&rules, true, false));
        assert!(ask(&rules, true, true));

        let level = |level| NotificationRule {
            level: Some(level),
            mute: None,
        };
        rules
            .servers
            .insert(server.clone(), level(NotificationLevel::All));
        assert!(ask(&rules, true, false));
        rules
            .channels
            .insert(channel.clone(), level(NotificationLevel::None));
        assert!(!ask(&rules, true, true));
        rules
            .channels
            .insert(channel.clone(), level(NotificationLevel::All));

        for (until, heard) in [(None, false), (Some(1_001), false), (Some(1_000), true)] {
            let mute = Some(Mute { until });
            rules.servers.entry(server.clone()).or_default().mute = mute;
            assert_eq!(ask(&rules, true, true), heard, "{until:?}");
        }
    }
}
