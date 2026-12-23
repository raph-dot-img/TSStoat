//! Name, e-mail, password and second factor of the Stoat account (ADR 0026).
//!
//! Nothing here is written to the disk. The secret of the authenticator application and the
//! recovery codes pass through the program once, because only the user can keep them.

use secrecy::{ExposeSecret, SecretString};
use tss_ipc::{self as ipc, AccountProof, Command, ErrorCode, Reply, SecretInput};
use tss_stoat::{ApiErrorKind, Delivery, Error, MfaAnswer, NewPassword};

use crate::clear::{Done, Learned, Orders, Result, failed};
use crate::qr;
use crate::session::shown_method;

/// Bounds on what a hostile instance can make the page show (I6).
const MAX_CODES: usize = 64;
const MAX_CODE_LENGTH: usize = 64;
/// The rule of Stoat for the password of the account.
const SHORTEST_PASSWORD: usize = 8;
const SECRET_LENGTH: std::ops::RangeInclusive<usize> = 16..=128;

/// A lost answer is not a refusal: the password can be the new one already.
pub(crate) fn written(error: Error) -> ipc::ApiError {
    // The server writes the mail before it saves, and answers 500 if it cannot.
    let refused = matches!(
        error,
        Error::Api {
            kind: ApiErrorKind::EmailFailed,
            ..
        }
    );
    if !refused && error.delivery() == Delivery::Unknown {
        ErrorCode::AnswerLost.into()
    } else {
        failed(error)
    }
}

fn secret(input: &SecretInput) -> SecretString {
    input.expose().to_owned().into()
}

pub(crate) fn answer(method: ipc::MfaMethod, code: &SecretInput) -> MfaAnswer {
    match method {
        ipc::MfaMethod::Totp => MfaAnswer::Totp(secret(code)),
        ipc::MfaMethod::Recovery => MfaAnswer::Recovery(secret(code)),
        ipc::MfaMethod::Password => MfaAnswer::Password(secret(code)),
    }
}

/// Stoat reads the whole account, then writes it back. Two of these orders at the same time could
/// undo each other, so they wait for their turn. A recovery code also changes the account.
pub(crate) const fn changes_account(command: &Command) -> bool {
    matches!(
        command,
        Command::ChangeUsername { .. }
            | Command::ChangeEmail { .. }
            | Command::ChangePassword { .. }
            | Command::BeginTotp { .. }
            | Command::ConfirmTotp { .. }
            | Command::DisableTotp { .. }
            | Command::ShowRecoveryCodes { .. }
            | Command::RenewRecoveryCodes { .. }
            | Command::RevokeAccountSession { .. }
            | Command::RevokeOtherAccountSessions { .. }
    )
}

impl Orders<'_> {
    pub(crate) async fn own_account(&self, command: Command) -> Result<Done> {
        let (client, action) = (self.client, self.action);
        match command {
            Command::GetAccount => return self.account_view().await,
            Command::ChangeUsername { username, password } => {
                // Stoat refuses it before it compares, with an error that explains nothing.
                if password.expose().chars().count() < SHORTEST_PASSWORD {
                    return Err(ErrorCode::InvalidCredentials.into());
                }
                let username = username.trim();
                let allowed = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
                if !username.chars().all(allowed) {
                    return Err(ErrorCode::InvalidUsername.into());
                }
                let user = client
                    .change_username(username, &secret(&password), action)
                    .await
                    .map_err(|error| match error {
                        // Only the name can still break the rules of the form.
                        Error::InvalidRequest(_)
                        | Error::Api {
                            kind: ApiErrorKind::FailedValidation,
                            ..
                        } => ErrorCode::InvalidUsername.into(),
                        error => written(error),
                    })?;
                return Ok(Done {
                    reply: Reply::Done,
                    learned: Learned {
                        users: vec![user],
                        ..Learned::default()
                    },
                });
            }
            Command::ChangeEmail {
                email,
                password,
                proof,
            } => {
                if password.expose().len() < SHORTEST_PASSWORD {
                    return Err(ErrorCode::InvalidCredentials.into());
                }
                let ticket = self.optional_ticket(proof.as_ref()).await?;
                client
                    .change_email(email.trim(), &secret(&password), ticket.as_ref(), action)
                    .await
            }
            Command::ChangePassword {
                current,
                new,
                proof,
            } => {
                // Before the proof: a recovery code would be lost for a typing error.
                if current.expose().len() < SHORTEST_PASSWORD {
                    return Err(ErrorCode::InvalidCredentials.into());
                }
                if new.expose().len() < SHORTEST_PASSWORD {
                    return Err(ErrorCode::WeakPassword.into());
                }
                let ticket = self.optional_ticket(proof.as_ref()).await?;
                let password = NewPassword {
                    current: secret(&current),
                    new: secret(&new),
                };
                client
                    .change_password(&password, ticket.as_ref(), action)
                    .await
            }
            Command::BeginTotp { proof } => return self.begin_totp(&proof).await,
            Command::ConfirmTotp { code } => client.enable_totp(secret(&code), action).await,
            Command::DisableTotp { proof } => {
                let ticket = self.proven(&proof).await?;
                client.disable_totp(&ticket, action).await
            }
            Command::ShowRecoveryCodes { proof } => {
                let ticket = self.proven(&proof).await?;
                let codes = client
                    .fetch_recovery_codes(&ticket)
                    .await
                    .map_err(written)?;
                return Ok(Reply::RecoveryCodes(shown_codes(&codes)?).into());
            }
            Command::RenewRecoveryCodes { proof } => {
                let codes = self.new_codes(&proof).await?;
                return Ok(Reply::RecoveryCodes(codes).into());
            }
            _ => return Err(ErrorCode::Unsupported.into()),
        }
        .map_err(written)?;
        Ok(Reply::Done.into())
    }

    async fn account_view(&self) -> Result<Done> {
        let account = self.client.fetch_account().await.map_err(failed)?;
        let status = self.client.fetch_mfa_status().await.map_err(failed)?;
        let methods = self.client.fetch_mfa_methods().await.map_err(failed)?;
        Ok(Reply::Account(ipc::AccountView {
            email: account.email.as_str().to_owned(),
            totp: status.totp_mfa,
            methods: methods.into_iter().filter_map(shown_method).collect(),
        })
        .into())
    }

    async fn proven(&self, proof: &AccountProof) -> Result<SecretString> {
        self.ticket(proof.method, &proof.code).await
    }

    async fn optional_ticket(&self, proof: Option<&AccountProof>) -> Result<Option<SecretString>> {
        match proof {
            Some(proof) => self.proven(proof).await.map(Some),
            None => Ok(None),
        }
    }

    async fn new_codes(&self, proof: &AccountProof) -> Result<Vec<SecretInput>> {
        let ticket = self.proven(proof).await?;
        let codes = self
            .client
            .regenerate_recovery_codes(&ticket, self.action)
            .await
            .map_err(written)?;
        shown_codes(&codes)
    }

    /// Gives the recovery codes with the secret, before the second factor is active: a user who
    /// loses the application without them loses the account. Codes that already exist stay valid.
    async fn begin_totp(&self, proof: &AccountProof) -> Result<Done> {
        let status = self.client.fetch_mfa_status().await.map_err(failed)?;
        if status.totp_mfa {
            return Err(ErrorCode::Conflict.into());
        }
        // A ticket serves once, so the same proof gives two of them.
        let recovery_codes = if status.recovery_active {
            let ticket = self.proven(proof).await?;
            let codes = self.client.fetch_recovery_codes(&ticket).await;
            shown_codes(&codes.map_err(failed)?)?
        } else {
            self.new_codes(proof).await?
        };
        let ticket = self.proven(proof).await?;
        let totp = self
            .client
            .generate_totp_secret(&ticket, self.action)
            .await
            .map_err(written)?;
        let key = totp.secret.expose_secret();
        if !SECRET_LENGTH.contains(&key.len())
            || !key.bytes().all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7'))
        {
            return Err(ErrorCode::InstanceRejected.into());
        }
        let state = self.views.state;
        let me = state.user(state.me()).ok_or(ErrorCode::NotFound)?;
        let address = SecretInput::from(format!(
            "otpauth://totp/Stoat:{}?secret={key}&issuer=Stoat",
            escaped(&format!("{}#{}", me.username, me.discriminator)),
        ));
        Ok(Reply::TotpSetup(ipc::TotpSetup {
            qr: qr::encode(address.expose().as_bytes()).ok_or(ErrorCode::Internal)?,
            secret: key.to_owned().into(),
            recovery_codes,
        })
        .into())
    }
}

fn shown_codes(codes: &[SecretString]) -> Result<Vec<SecretInput>> {
    let valid = |code: &str| {
        (1..=MAX_CODE_LENGTH).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_graphic())
    };
    if codes.is_empty()
        || codes.len() > MAX_CODES
        || !codes.iter().all(|code| valid(code.expose_secret()))
    {
        return Err(ErrorCode::InstanceRejected.into());
    }
    Ok(codes
        .iter()
        .map(|code| code.expose_secret().to_owned().into())
        .collect())
}

/// Percent-encoding for one part of an address.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_add_a_parameter_to_the_address() {
        assert_eq!(escaped("é&secret=x#0001"), "%C3%A9%26secret%3Dx%230001");
    }

    #[test]
    fn i6_strange_recovery_codes_are_refused() {
        let codes = |list: &[&str]| {
            let list: Vec<_> = list.iter().map(|code| SecretString::from(*code)).collect();
            shown_codes(&list).is_ok()
        };
        assert!(codes(&["abcde-12345"]));
        let long = "a".repeat(MAX_CODE_LENGTH + 1);
        for list in [
            &[][..],
            &[""],
            &["two words"],
            &["\u{202e}abc"],
            &[&long],
            &["a"; MAX_CODES + 1],
        ] {
            assert!(!codes(list), "{list:?}");
        }
    }
}
