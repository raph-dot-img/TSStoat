use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::auth::MfaAnswer;
use super::{Client, check_length};
use crate::action::HumanAction;
use crate::error::Result;
use crate::http::Call;
use crate::model::{AccountInfo, ChannelUnread, MfaMethod, MfaStatus, UserSettings};
use crate::routes::Route;

pub struct NewPassword {
    pub current: SecretString,
    pub new: SecretString,
}

/// Secret to enter in an authenticator application.
#[derive(Deserialize)]
pub struct TotpSecret {
    pub secret: SecretString,
}

impl Client {
    pub async fn fetch_account(&self) -> Result<AccountInfo> {
        self.get(Call::read(Route::FetchAccount, &[])?).await
    }

    /// The ticket is necessary when a second factor is active.
    pub async fn change_password(
        &self,
        password: &NewPassword,
        ticket: Option<&SecretString>,
        action: &HumanAction,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            password: &'a str,
            current_password: &'a str,
        }
        let body = Body {
            password: password.new.expose_secret(),
            current_password: password.current.expose_secret(),
        };
        self.run(
            Call::write(Route::ChangePassword, &[], action)
                .json(&body)?
                .ticket(ticket),
        )
        .await
    }

    pub async fn change_email(
        &self,
        email: &str,
        current_password: &SecretString,
        ticket: Option<&SecretString>,
        action: &HumanAction,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Body<'a> {
            email: &'a str,
            current_password: &'a str,
        }
        let body = Body {
            email,
            current_password: current_password.expose_secret(),
        };
        self.run(
            Call::write(Route::ChangeEmail, &[], action)
                .json(&body)?
                .ticket(ticket),
        )
        .await
    }

    pub async fn change_username(
        &self,
        username: &str,
        password: &SecretString,
        action: &HumanAction,
    ) -> Result<crate::model::User> {
        #[derive(Serialize)]
        struct Body<'a> {
            username: &'a str,
            password: &'a str,
        }
        check_length(username, 2, 32, "user name length")?;
        let body = Body {
            username,
            password: password.expose_secret(),
        };
        self.get(Call::write(Route::ChangeUsername, &[], action).json(&body)?)
            .await
    }

    pub async fn fetch_mfa_status(&self) -> Result<MfaStatus> {
        self.get(Call::read(Route::FetchMfaStatus, &[])?).await
    }

    pub async fn fetch_mfa_methods(&self) -> Result<Vec<MfaMethod>> {
        self.list(Call::read(Route::FetchMfaMethods, &[])?).await
    }

    pub async fn fetch_recovery_codes(&self, ticket: &SecretString) -> Result<Vec<SecretString>> {
        self.get(Call::read(Route::FetchRecoveryCodes, &[])?.ticket(Some(ticket)))
            .await
    }

    pub async fn regenerate_recovery_codes(
        &self,
        ticket: &SecretString,
        action: &HumanAction,
    ) -> Result<Vec<SecretString>> {
        self.get(Call::write(Route::RegenerateRecoveryCodes, &[], action).ticket(Some(ticket)))
            .await
    }

    pub async fn generate_totp_secret(
        &self,
        ticket: &SecretString,
        action: &HumanAction,
    ) -> Result<TotpSecret> {
        self.get(Call::write(Route::GenerateTotpSecret, &[], action).ticket(Some(ticket)))
            .await
    }

    /// Activates the second factor. The code proves that the application has the secret.
    pub async fn enable_totp(&self, code: SecretString, action: &HumanAction) -> Result<()> {
        self.run(Call::write(Route::EnableTotp, &[], action).json(&MfaAnswer::Totp(code).body())?)
            .await
    }

    pub async fn disable_totp(&self, ticket: &SecretString, action: &HumanAction) -> Result<()> {
        self.run(Call::write(Route::DisableTotp, &[], action).ticket(Some(ticket)))
            .await
    }

    pub async fn acknowledge_policy(&self, action: &HumanAction) -> Result<()> {
        self.run(Call::write(Route::AcknowledgePolicy, &[], action))
            .await
    }

    /// Reads settings that the account shares between its clients. The server can read them.
    pub async fn fetch_settings(&self, keys: &[&str]) -> Result<UserSettings> {
        #[derive(Serialize)]
        struct Body<'a> {
            keys: &'a [&'a str],
        }
        self.get(Call::read(Route::FetchSettings, &[])?.json(&Body { keys })?)
            .await
    }

    /// Writes shared settings. The server can read them: never put a secret here.
    pub async fn set_settings(
        &self,
        values: &HashMap<String, String>,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(Call::write(Route::SetSettings, &[], action).json(values)?)
            .await
    }

    pub async fn fetch_unreads(&self) -> Result<Vec<ChannelUnread>> {
        self.list(Call::read(Route::FetchUnreads, &[])?).await
    }
}
