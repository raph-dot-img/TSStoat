use std::collections::HashMap;

use secrecy::{ExposeSecret, SecretString};
use tss_stoat::model::MfaMethod;
use tss_stoat::{
    ApiErrorKind, Client, Credentials, Error, LoginOutcome, MfaAnswer, NewPassword, Session,
};

use crate::{click, client, connector, id, mock};

fn credentials(user: &tss_mock::TestUser) -> Credentials {
    Credentials {
        email: user.email.clone(),
        password: user.password.clone().into(),
    }
}

fn success(outcome: LoginOutcome) -> (Client, Session) {
    match outcome {
        LoginOutcome::Success(client, session) => (client, session),
        _ => panic!("the sign-in did not succeed"),
    }
}

fn password(user: &tss_mock::TestUser) -> MfaAnswer {
    MfaAnswer::Password(user.password.clone().into())
}

#[tokio::test]
async fn login_without_second_factor() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let connector = connector(&mock).await;
    let (client, session) = success(
        connector
            .login(&credentials(&user), "TSStoat", &click())
            .await
            .unwrap(),
    );
    assert_eq!(session.user_id, id(&user.id));
    assert_eq!(client.fetch_self().await.unwrap().username, "alice");
    assert!(!client.needs_onboarding().await.unwrap());
    let sessions = client.fetch_sessions().await.unwrap();
    assert_eq!((sessions.len(), sessions[0].name.as_str()), (1, "TSStoat"));

    // The stored token opens the same account again.
    let again = connector.resume(session.token.clone()).await.unwrap();
    assert_eq!(again.user_id(), client.user_id());

    again.logout(&click()).await.unwrap();
    assert!(client.fetch_self().await.unwrap_err().is_invalid_session());
    mock.assert_no_violation();
}

#[tokio::test]
async fn login_with_totp_and_with_a_recovery_code() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let secret = mock.enable_totp(&user);
    let connector = connector(&mock).await;
    for answer in [
        MfaAnswer::Totp(tss_mock::totp_code(&secret).into()),
        MfaAnswer::Recovery("recovery-one".into()),
    ] {
        let LoginOutcome::Mfa { ticket, methods } = connector
            .login(&credentials(&user), "TSStoat", &click())
            .await
            .unwrap()
        else {
            panic!("a second factor is necessary")
        };
        assert_eq!(methods, [MfaMethod::Totp, MfaMethod::Recovery]);
        // A wrong code does not lose the ticket.
        let wrong = connector
            .login_mfa(&ticket, &MfaAnswer::Totp("abc".into()), "TSStoat", &click())
            .await;
        assert!(matches!(
            wrong,
            Err(Error::Api {
                status: 401,
                kind: ApiErrorKind::InvalidToken
            })
        ));
        let (client, _) = success(
            connector
                .login_mfa(&ticket, &answer, "TSStoat", &click())
                .await
                .unwrap(),
        );
        assert_eq!(client.user_id(), &id(&user.id));
    }
    mock.assert_no_violation();
}

#[tokio::test]
async fn login_ticket_ends_after_three_wrong_codes() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let secret = mock.enable_totp(&user);
    let connector = connector(&mock).await;
    let LoginOutcome::Mfa { ticket, .. } = connector
        .login(&credentials(&user), "TSStoat", &click())
        .await
        .unwrap()
    else {
        panic!("a second factor is necessary")
    };
    for _ in 0..3 {
        assert!(
            connector
                .login_mfa(&ticket, &MfaAnswer::Totp("0".into()), "TSStoat", &click())
                .await
                .is_err()
        );
    }
    let good = MfaAnswer::Totp(tss_mock::totp_code(&secret).into());
    assert!(
        connector
            .login_mfa(&ticket, &good, "TSStoat", &click())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn wrong_password_is_refused() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let wrong = Credentials {
        email: user.email.clone(),
        password: "wrong".into(),
    };
    let result = connector(&mock)
        .await
        .login(&wrong, "TSStoat", &click())
        .await;
    assert!(matches!(
        result,
        Err(Error::Api {
            status: 401,
            kind: ApiErrorKind::InvalidCredentials
        })
    ));
}

#[tokio::test]
async fn sessions_are_managed_with_a_ticket() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let (first, second, third) = (
        client(&mock, &user).await,
        client(&mock, &user).await,
        client(&mock, &user).await,
    );
    let sessions = first.fetch_sessions().await.unwrap();
    assert_eq!(sessions.len(), 3);
    let renamed = first
        .rename_session(&sessions[0].id, "Laptop", &click())
        .await
        .unwrap();
    assert_eq!(renamed.name.as_str(), "Laptop");

    let ticket = first
        .create_mfa_ticket(&password(&user), &click())
        .await
        .unwrap();
    first
        .revoke_session(&sessions[1].id, &ticket, &click())
        .await
        .unwrap();
    assert!(second.fetch_self().await.is_err());
    // A ticket serves once.
    assert!(
        first
            .revoke_other_sessions(&ticket, &click())
            .await
            .is_err()
    );
    let ticket = first
        .create_mfa_ticket(&password(&user), &click())
        .await
        .unwrap();
    first
        .revoke_other_sessions(&ticket, &click())
        .await
        .unwrap();
    assert!(third.fetch_self().await.is_err());
    assert!(first.fetch_self().await.is_ok());
    mock.assert_no_violation();
}

#[tokio::test]
async fn second_factor_is_managed_from_the_client() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let client = client(&mock, &user).await;
    let ticket = || async {
        client
            .create_mfa_ticket(&password(&user), &click())
            .await
            .unwrap()
    };
    assert!(!client.fetch_mfa_status().await.unwrap().totp_mfa);
    assert_eq!(
        client.fetch_mfa_methods().await.unwrap(),
        [MfaMethod::Password]
    );

    let codes = client
        .regenerate_recovery_codes(&ticket().await, &click())
        .await
        .unwrap();
    let read = client.fetch_recovery_codes(&ticket().await).await.unwrap();
    assert_eq!(codes.len(), 10);
    assert_eq!(codes[0].expose_secret(), read[0].expose_secret());

    let totp = client
        .generate_totp_secret(&ticket().await, &click())
        .await
        .unwrap();
    let code = tss_mock::totp_code(totp.secret.expose_secret());
    client
        .enable_totp(code.clone().into(), &click())
        .await
        .unwrap();
    let status = client.fetch_mfa_status().await.unwrap();
    assert!(status.totp_mfa && status.recovery_active);

    let ticket = client
        .create_mfa_ticket(&MfaAnswer::Totp(code.into()), &click())
        .await
        .unwrap();
    client.disable_totp(&ticket, &click()).await.unwrap();
    assert!(!client.fetch_mfa_status().await.unwrap().totp_mfa);
    mock.assert_no_violation();
}

#[tokio::test]
async fn account_details_change() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let client = client(&mock, &user).await;
    let current = SecretString::from(user.password.clone());
    assert_eq!(
        client.fetch_account().await.unwrap().email.as_str(),
        "a***@example.org"
    );

    client
        .change_email("new@example.org", &current, None, &click())
        .await
        .unwrap();
    assert_eq!(
        client
            .change_username("alicia", &current, &click())
            .await
            .unwrap()
            .username,
        "alicia"
    );
    let change = NewPassword {
        current: current.clone(),
        new: "a longer password".into(),
    };
    client
        .change_password(&change, None, &click())
        .await
        .unwrap();
    assert!(
        client
            .change_password(&change, None, &click())
            .await
            .is_err()
    );

    let login = Credentials {
        email: "new@example.org".into(),
        password: "a longer password".into(),
    };
    success(
        connector(&mock)
            .await
            .login(&login, "TSStoat", &click())
            .await
            .unwrap(),
    );
    client.acknowledge_policy(&click()).await.unwrap();
    mock.assert_no_violation();
}

#[tokio::test]
async fn password_change_needs_a_ticket_when_mfa_is_active() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let secret = mock.enable_totp(&user);
    let client = client(&mock, &user).await;
    let change = NewPassword {
        current: user.password.clone().into(),
        new: "a longer password".into(),
    };
    assert!(
        client
            .change_password(&change, None, &click())
            .await
            .is_err()
    );
    let answer = MfaAnswer::Totp(tss_mock::totp_code(&secret).into());
    let ticket = client.create_mfa_ticket(&answer, &click()).await.unwrap();
    client
        .change_password(&change, Some(&ticket), &click())
        .await
        .unwrap();
    mock.assert_no_violation();
}

#[tokio::test]
async fn shared_settings_are_read_back() {
    let mock = mock().await;
    let user = mock.create_user("alice");
    let client = client(&mock, &user).await;
    let values = HashMap::from([("theme".to_owned(), "{\"dark\":true}".to_owned())]);
    client.set_settings(&values, &click()).await.unwrap();
    let read = client.fetch_settings(&["theme", "missing"]).await.unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read["theme"].1.as_str(), "{\"dark\":true}");
    assert!(client.fetch_unreads().await.unwrap().is_empty());
    mock.assert_no_violation();
}
