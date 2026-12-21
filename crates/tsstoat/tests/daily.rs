//! A day with the real program: Chromium, the local server, the vault and the
//! client, against the simulated Stoat server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../tss-web/tests/support/browser.rs"]
#[allow(dead_code)]
mod browser;

use std::sync::Arc;

use browser::Browser;
use tss_mock::{MockServer, Options, TestUser};
use tss_store::Profile;
use tss_web::LocalServer;
use tsstoat::backend::RealBackend;

const PASSPHRASE: &str = "velours-cactus-orbite-lundi";

struct Day {
    mock: MockServer,
    bob: TestUser,
    browser: Browser,
    base: tempfile::TempDir,
}

/// Creates the vault and signs in, through the interface only.
async fn morning() -> Day {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let base = tempfile::tempdir().unwrap();
    let profile = Profile::open(base.path(), "test").unwrap();
    let backend = Arc::new(RealBackend::with_default_instance(
        profile,
        "test",
        &mock.url(),
    ));
    let server = LocalServer::bind(0).await.unwrap();
    let url = server.launcher().one_time_url().unwrap();
    tokio::spawn(server.serve(backend, std::future::pending()));

    let mut browser = Browser::start(1200, 800).await;
    browser.open(&url).await;
    browser.click("J'ai lu ces limites").await;
    browser.fill("Phrase secrète", PASSPHRASE).await;
    browser.fill("Répète la phrase secrète", PASSPHRASE).await;
    browser.click("Créer le coffre").await;
    browser.fill("E-mail", &alice.email).await;
    browser.fill("Mot de passe", &alice.password).await;
    browser.click("Se connecter").await;
    browser.wait_text("bob").await;
    Day {
        mock,
        bob,
        browser,
        base,
    }
}

impl Day {
    /// Channel of the last message that the user sent.
    fn channel(&self) -> String {
        let records = self.mock.records();
        let sent = records
            .iter()
            .rfind(|record| record.operation == "POST /channels/{target}/messages");
        sent.unwrap().path.split('/').nth(2).unwrap().to_owned()
    }

    fn files_contain(&self, needle: &[u8]) -> bool {
        let directory = self.base.path().join("profile-test");
        std::fs::read_dir(directory).unwrap().any(|file| {
            let content = std::fs::read(file.unwrap().path()).unwrap();
            content.windows(needle.len()).any(|part| part == needle)
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_day_in_clear_text() {
    let mut day = morning().await;
    let b = &mut day.browser;
    b.screenshot("real-friends").await;

    // Open the conversation with a friend, and write.
    b.click("Écrire un message").await;
    b.wait_text("Le prochain message part en clair").await;
    b.click_css("#composer").await;
    b.insert("Bonjour *Bob*, LOUTRE-7421").await;
    b.key("Enter").await;
    b.wait("[...document.querySelectorAll('.message .text em')].some(e => e.innerText === 'Bob')")
        .await;
    b.wait("document.querySelector('#composer').value === ''")
        .await;
    while !day.mock.has_received("LOUTRE-7421".as_bytes()) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // Bob answers, and the answer appears without a click.
    let channel = day.channel();
    day.mock
        .post(&channel, &day.bob.id, "Salut ! On sort le kayak ?");
    let b = &mut day.browser;
    b.wait_text("On sort le kayak ?").await;

    // A file.
    b.choose_file(".composer input[type=file]", "plan.txt", "rive gauche")
        .await;
    b.wait("!document.querySelector('.send').disabled").await;
    b.click("Envoyer").await;
    b.wait("document.querySelector('.message .attachment')?.innerText.includes('plan.txt')")
        .await;

    // The instance refuses a message. The user sees it, and one click is enough.
    day.mock.fail_next(
        "POST /channels/{target}/messages",
        tss_mock::Fault::Status(403),
    );
    while !day.mock.has_received(b"rive gauche") {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let b = &mut day.browser;
    b.click_css("#composer").await;
    b.insert("Samedi à neuf heures").await;
    b.key("Enter").await;
    b.wait_text("Non envoyé").await;
    b.screenshot("real-refused").await;
    b.click("Réessayer").await;
    b.wait("!document.body.innerText.includes('Non envoyé')")
        .await;

    // Lock, then open again: the conversation is back, and the disk is silent.
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    assert_eq!(
        b.eval("document.documentElement.outerHTML.includes('kayak')")
            .await,
        false
    );
    b.fill("Phrase secrète", PASSPHRASE).await;
    b.click("Déverrouiller").await;
    b.wait("document.querySelector('.panel')?.textContent.includes('bob')")
        .await;
    b.click("bob").await;
    b.wait_text("Samedi à neuf heures").await;
    b.wait_text("On sort le kayak ?").await;
    b.screenshot("real-conversation").await;
    assert!(b.problems.is_empty(), "{:#?}", b.problems);
    assert!(!day.files_contain(b"LOUTRE-7421"));
    day.mock.assert_no_violation();
}
