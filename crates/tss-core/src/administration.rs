//! Orders for the people who look after a server, and the few orders about the account itself.

use serde::Deserialize;
use serde::de::IntoDeserializer;
use serde::de::value::{Error as ValueError, StrDeserializer};
use serde_json::Value;
use tss_ipc::{self as ipc, Change, Command, ErrorCode, Reply};
use tss_stoat::AuditLogQuery;
use tss_stoat::Id;
use tss_stoat::model::{AuditLog, AuditLogEntry, FileTag, PolicyChange};

use crate::clear::{Done, Learned, Orders, Result, failed, stoat, stoat_all};
use crate::session::shown_method;
use crate::views;

/// Entries of the audit log in one answer.
const PAGE: u8 = 50;

impl Orders<'_> {
    pub(crate) async fn administration(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::ListMfaMethods => {
                let methods = client.fetch_mfa_methods().await.map_err(failed)?;
                let methods = methods.into_iter().filter_map(shown_method).collect();
                return Ok(Reply::MfaMethods(methods).into());
            }
            Command::ListPolicyChanges => {
                let changes = self.views.state.policy_changes();
                return Ok(Reply::PolicyChanges(changes.iter().map(policy).collect()).into());
            }
            Command::AcceptPolicyChanges => {
                client.acknowledge_policy(action).await.map_err(failed)?;
                return Ok(Done {
                    reply: Reply::Done,
                    learned: Learned {
                        policies_accepted: true,
                        ..Learned::default()
                    },
                });
            }
            Command::MarkServerRead { server } => client.ack_server(&stoat(&server)?, action).await,
            Command::OrderRoles { server, roles } => client
                .edit_role_ranks(&stoat(&server)?, &stoat_all(&roles)?, action)
                .await
                .map(drop),
            Command::FetchAuditLog { server, before } => {
                let query = AuditLogQuery {
                    before: before.as_ref().map(stoat).transpose()?,
                    limit: Some(PAGE),
                    ..AuditLogQuery::default()
                };
                let log = client
                    .fetch_audit_logs(&stoat(&server)?, &query)
                    .await
                    .map_err(failed)?;
                return Ok(self.audit_log(log));
            }
            Command::FetchEmoji { emoji } => {
                let emoji = client.fetch_emoji(&stoat(&emoji)?).await.map_err(failed)?;
                let view = self.views.emoji(&emoji).ok_or(ErrorCode::NotFound)?;
                return Ok(Reply::Emoji(view).into());
            }
            Command::CreateEmoji {
                server,
                name,
                image,
            } => {
                let server = stoat(&server)?;
                let file = self
                    .publish(&Change::Set(image), FileTag::Emojis)
                    .await?
                    .ok_or(ErrorCode::NotFound)?;
                client
                    .create_emoji(&file, &server, &name, action)
                    .await
                    .map(drop)
            }
            Command::RenameEmoji { emoji, name } => client
                .edit_emoji(&stoat(&emoji)?, &name, action)
                .await
                .map(drop),
            Command::DeleteEmoji { emoji } => client.delete_emoji(&stoat(&emoji)?, action).await,
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(failed)?;
        Ok(Reply::Done.into())
    }

    fn audit_log(&self, log: AuditLog) -> Done {
        let page = ipc::AuditLogPage {
            has_older: log.audit_logs.len() >= usize::from(PAGE),
            entries: log.audit_logs.iter().map(audit_entry).collect(),
            users: self.views.users(&log.users),
        };
        Done {
            reply: Reply::AuditLog(page),
            learned: Learned {
                users: log.users,
                ..Learned::default()
            },
        }
    }
}

fn policy(change: &PolicyChange) -> ipc::PolicyChangeView {
    ipc::PolicyChangeView {
        description: change.description.as_str().to_owned(),
        url: change.url.as_str().to_owned(),
        effective_at: views::date(change.effective_time),
    }
}

fn audit_entry(entry: &AuditLogEntry) -> ipc::AuditEntryView {
    let details = &entry.action.details;
    let text = |name: &str| details.get(name).and_then(Value::as_str);
    let known = |name: &str| text(name).and_then(|text| Id::parse(text).ok());
    let target = entry
        .target
        .clone()
        .or_else(|| known("user"))
        .or_else(|| known("author"));
    let kind: StrDeserializer<'_, ValueError> = entry.action.kind.as_str().into_deserializer();
    ipc::AuditEntryView {
        id: views::id(&entry.id),
        at: views::millis(entry.id.created_at()),
        by: views::id(&entry.user),
        kind: ipc::AuditKind::deserialize(kind).unwrap_or(ipc::AuditKind::Unknown),
        target: target.as_ref().map(views::id),
        channel: known("channel").as_ref().map(views::id),
        role: known("role").as_ref().map(views::id),
        // The object may no longer exist, so the page cannot find its name.
        name: text("name").map(str::to_owned),
        count: details.get("count").and_then(Value::as_u64),
        reason: entry.reason.as_ref().map(|text| text.as_str().to_owned()),
    }
}
