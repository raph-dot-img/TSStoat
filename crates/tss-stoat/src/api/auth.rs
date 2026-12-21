use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};

use super::{Client, Connector};
use crate::action::HumanAction;
use crate::error::{Error, Result};
use crate::http::Call;
use crate::ids::Id;
use crate::model::{MfaMethod, SessionInfo, lossy_vec};
use crate::routes::Route;

/// E-mail and password of a Stoat account.
pub struct Credentials {
    pub email: String,
    pub password: SecretString,
}

/// Answer to a second factor or to a confirmation of identity.
pub enum MfaAnswer {
    Totp(SecretString),
    Recovery(SecretString),
    Password(SecretString),
}

impl fmt::Debug for MfaAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Totp(_) => "Totp",
            Self::Recovery(_) => "Recovery",
            Self::Password(_) => "Password",
        })
    }
}

/// A new session. The token gives full access to the account.
pub struct Session {
    pub id: Id,
    pub user_id: Id,
    pub token: SecretString,
}

pub enum LoginOutcome {
    /// Signed in. Store the session in the vault.
    Success(Client, Session),
    /// The account needs a second factor. Call `login_mfa` with the ticket.
    Mfa {
        ticket: SecretString,
        methods: Vec<MfaMethod>,
    },
    Disabled,
}

#[derive(Serialize)]
struct EmailLogin<'a> {
    email: &'a str,
    password: &'a str,
    friendly_name: &'a str,
}

/// The server reads the kind of answer from the name of the field.
#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum MfaBody<'a> {
    Totp { totp_code: &'a str },
    Recovery { recovery_code: &'a str },
    Password { password: &'a str },
}

impl MfaAnswer {
    pub(crate) fn body(&self) -> MfaBody<'_> {
        match self {
            Self::Totp(code) => MfaBody::Totp {
                totp_code: code.expose_secret(),
            },
            Self::Recovery(code) => MfaBody::Recovery {
                recovery_code: code.expose_secret(),
            },
            Self::Password(password) => MfaBody::Password {
                password: password.expose_secret(),
            },
        }
    }
}

#[derive(Serialize)]
struct MfaLogin<'a> {
    mfa_ticket: &'a str,
    mfa_response: MfaBody<'a>,
    friendly_name: &'a str,
}

#[derive(Deserialize)]
#[serde(tag = "result")]
enum LoginResponse {
    Success {
        #[serde(rename = "_id")]
        id: Id,
        user_id: Id,
        token: SecretString,
    },
    #[serde(rename = "MFA")]
    Mfa {
        ticket: SecretString,
        #[serde(deserialize_with = "lossy_vec")]
        allowed_methods: Vec<MfaMethod>,
    },
    Disabled {},
}

impl Connector {
    /// Signs in with an e-mail and a password. `session_name` appears in the list of sessions.
    pub async fn login(
        &self,
        credentials: &Credentials,
        session_name: &str,
        action: &HumanAction,
    ) -> Result<LoginOutcome> {
        let body = EmailLogin {
            email: &credentials.email,
            password: credentials.password.expose_secret(),
            friendly_name: session_name,
        };
        self.finish_login(Call::write(Route::Login, &[], action).json(&body)?)
            .await
    }

    /// Second step of the sign-in. A wrong code gives an error, and the ticket can be used again.
    /// The server drops the ticket after 3 wrong codes.
    pub async fn login_mfa(
        &self,
        ticket: &SecretString,
        answer: &MfaAnswer,
        session_name: &str,
        action: &HumanAction,
    ) -> Result<LoginOutcome> {
        let body = MfaLogin {
            mfa_ticket: ticket.expose_secret(),
            mfa_response: answer.body(),
            friendly_name: session_name,
        };
        self.finish_login(Call::write(Route::Login, &[], action).json(&body)?)
            .await
    }

    async fn finish_login(&self, call: Call<'_>) -> Result<LoginOutcome> {
        Ok(
            match self.http.json(&self.instance.api, None, call).await? {
                LoginResponse::Success { id, user_id, token } => {
                    if token.expose_secret().is_empty() {
                        return Err(Error::InvalidResponse("empty session token"));
                    }
                    let client = Client {
                        connector: self.clone(),
                        token: token.clone().into(),
                        user_id: user_id.clone(),
                    };
                    LoginOutcome::Success(client, Session { id, user_id, token })
                }
                LoginResponse::Mfa {
                    ticket,
                    allowed_methods,
                } => LoginOutcome::Mfa {
                    ticket,
                    methods: allowed_methods,
                },
                LoginResponse::Disabled {} => LoginOutcome::Disabled,
            },
        )
    }
}

#[derive(Deserialize)]
struct Ticket {
    token: SecretString,
}

impl Client {
    /// Ends the current session on the server.
    pub async fn logout(&self, action: &HumanAction) -> Result<()> {
        self.run(Call::write(Route::Logout, &[], action)).await
    }

    pub async fn fetch_sessions(&self) -> Result<Vec<SessionInfo>> {
        self.list(Call::read(Route::FetchSessions, &[])?).await
    }

    /// Confirms the identity of the user. Sensitive calls need the ticket, which serves once.
    /// Without a second factor, the password is the expected answer.
    pub async fn create_mfa_ticket(
        &self,
        answer: &MfaAnswer,
        action: &HumanAction,
    ) -> Result<SecretString> {
        let ticket: Ticket = self
            .get(Call::write(Route::CreateMfaTicket, &[], action).json(&answer.body())?)
            .await?;
        Ok(ticket.token)
    }

    pub async fn revoke_session(
        &self,
        session: &Id,
        ticket: &SecretString,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(
            Call::write(Route::RevokeSession, &[session.as_str()], action).ticket(Some(ticket)),
        )
        .await
    }

    /// Ends every session except the current one.
    pub async fn revoke_other_sessions(
        &self,
        ticket: &SecretString,
        action: &HumanAction,
    ) -> Result<()> {
        self.run(
            Call::write(Route::RevokeAllSessions, &[], action)
                .query("revoke_self", Some(false))
                .ticket(Some(ticket)),
        )
        .await
    }

    pub async fn rename_session(
        &self,
        session: &Id,
        name: &str,
        action: &HumanAction,
    ) -> Result<SessionInfo> {
        #[derive(Serialize)]
        struct Body<'a> {
            friendly_name: &'a str,
        }
        self.get(
            Call::write(Route::RenameSession, &[session.as_str()], action).json(&Body {
                friendly_name: name,
            })?,
        )
        .await
    }

    /// `true` when the account has no user name yet. The official client must finish the sign-up.
    pub async fn needs_onboarding(&self) -> Result<bool> {
        #[derive(Deserialize)]
        struct Hello {
            onboarding: bool,
        }
        self.get(Call::read(Route::NeedsOnboarding, &[])?)
            .await
            .map(|hello: Hello| hello.onboarding)
    }
}
