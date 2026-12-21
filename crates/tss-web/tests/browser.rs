//! A day in the life of the interface, in a real browser, with the real server
//! and an invented program behind it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;
use support::browser::Browser;
use support::demo::{Demo, PASSPHRASE, PASSWORD, channel, message, user};
use tss_ipc::*;
use tss_web::*;

async fn start() -> (Arc<Demo>, Launcher) {
    let server = LocalServer::bind(0).await.unwrap();
    let launcher = server.launcher();
    let demo = Arc::new(Demo::default());
    tokio::spawn(server.serve(Arc::clone(&demo), std::future::pending()));
    (demo, launcher)
}

/// Opens the interface as the program does, and goes to the conversations.
async fn signed_in(width: u32, height: u32) -> (Arc<Demo>, Launcher, Browser) {
    let (demo, launcher) = start().await;
    let mut browser = Browser::start(width, height).await;
    browser.open(&launcher.one_time_url().unwrap()).await;
    browser.click("J'ai lu ces limites").await;
    browser.fill("Phrase secrète", PASSPHRASE).await;
    browser.fill("Répète la phrase secrète", PASSPHRASE).await;
    browser.click("Créer le coffre").await;
    browser.fill("E-mail", "otter@example.org").await;
    browser.fill("Mot de passe", PASSWORD).await;
    browser.click("Se connecter").await;
    browser.fill("Code de l'application", "123456").await;
    browser.click("Se connecter").await;
    // On a small screen the list exists but is hidden.
    browser
        .wait("document.querySelector('.panel')?.textContent.includes('Sortie kayak')")
        .await;
    (demo, launcher, browser)
}

fn no_problem(browser: &Browser) {
    assert!(browser.problems.is_empty(), "{:#?}", browser.problems);
}

fn last_command(demo: &Demo) -> String {
    format!("{:?}", demo.state().log.last().unwrap())
}

#[tokio::test]
async fn first_launch_to_conversations() {
    let (_demo, launcher) = start().await;
    let mut browser = Browser::start(1200, 800).await;

    // The launch file, as the program opens it.
    let dir = tempfile::tempdir().unwrap();
    let file = LaunchFile::create(&launcher, dir.path()).unwrap();
    browser
        .open(&format!("file://{}", file.path().display()))
        .await;
    browser.wait_text("n'a pas eu d'audit externe").await;
    drop(file);
}

#[tokio::test]
async fn access_needs_the_program() {
    let (_demo, launcher) = start().await;
    let mut browser = Browser::start(1000, 700).await;
    let url = launcher.one_time_url().unwrap();
    browser.open(&url).await;
    browser.wait_text("Bienvenue").await;
    // The token leaves the address bar.
    assert_eq!(browser.eval("location.href.includes('#')").await, false);
    // Another tab has its own storage, and the token worked already.
    browser.eval("sessionStorage.clear()").await;
    browser.open("about:blank").await;
    browser.open(&url).await;
    browser.wait_text("Ouvre TSStoat depuis le programme").await;
}

#[tokio::test]
async fn daily_use() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;

    // Read.
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    b.wait("document.querySelector('.attachment img')?.naturalWidth === 320")
        .await;
    b.screenshot("clear-light").await;
    assert_eq!(b.eval("window.pwned === undefined").await, true);
    assert_eq!(
        b.eval("document.querySelectorAll('.timeline script, .timeline img[src=x], .timeline a').length").await,
        0
    );
    // The SVG is only a download.
    assert_eq!(
        b.eval("document.querySelectorAll('.attachment img').length")
            .await,
        1
    );

    // Write.
    b.click_css("#composer").await;
    b.insert("Bonjour *Alice* <b>x</b>").await;
    b.key("Enter").await;
    b.wait(
        "[...document.querySelectorAll('.message .text em')].some(e => e.innerText === 'Alice')",
    )
    .await;
    b.wait_text("<b>x</b>").await;
    b.wait("document.querySelector('#composer').value === ''")
        .await;

    // Edit with the arrow key.
    b.click_css("#composer").await;
    b.key("ArrowUp").await;
    b.wait_text("Modification du message").await;
    b.eval("document.querySelector('#composer').select()").await;
    b.insert("Texte corrigé").await;
    b.key("Enter").await;
    b.wait_text("Texte corrigé").await;
    b.wait_text("modifié").await;

    // Reply, then react.
    b.tool("Répondre").await;
    b.wait_text("Réponse à Raphaël").await;
    b.insert("Ma réponse").await;
    b.key("Enter").await;
    b.wait("document.querySelectorAll('.quoted').length === 2")
        .await;
    b.tool("Réagir").await;
    b.click("🦦").await;
    b.wait("document.querySelector('.reaction.mine')?.innerText.includes('🦦')")
        .await;

    // Delete, after a question.
    b.tool("Supprimer").await;
    b.click("Confirmer").await;
    b.wait("!document.body.innerText.includes('Ma réponse')")
        .await;

    // A failure is visible, and a retry is one click.
    demo.state().fail_next_send = Some(ErrorCode::Offline);
    b.click_css("#composer").await;
    b.insert("Message en panne").await;
    b.key("Enter").await;
    b.wait_text("Non envoyé : Hors ligne.").await;
    b.click("Réessayer").await;
    b.wait("!document.body.innerText.includes('Non envoyé')")
        .await;

    // Receive.
    let now = b.eval("Date.now()").await.as_f64().unwrap() as i64;
    demo.receive(message(
        "new",
        "alice",
        "alice",
        now,
        "Message reçu en direct",
    ));
    b.wait_text("Message reçu en direct").await;

    // Search.
    b.click("Rechercher").await;
    b.fill("Rechercher", "itinéraire").await;
    b.key("Enter").await;
    b.wait("document.querySelector('.results')?.innerText.includes('itinéraire')")
        .await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    no_problem(b);
}

#[tokio::test]
async fn i4_the_state_is_visible_and_i5_a_key_change_blocks() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;

    b.click("Alice").await;
    b.wait_text("Le prochain message part en clair").await;
    b.click("Activer le chiffrement").await;
    b.wait_text("La conversation reste en clair jusqu'à l'acceptation")
        .await;
    b.wait_text("Le prochain message part en clair").await;

    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    b.wait_text("Chiffré et vérifié").await;
    b.wait_text("est arrivé EN CLAIR dans une conversation chiffrée")
        .await;
    b.wait_text("Renouveler la session").await;
    b.screenshot("encrypted-light").await;
    b.click_css("#composer").await;
    b.insert("secret").await;
    b.key("Enter").await;
    b.wait("[...document.querySelectorAll('.message .text')].some(e => e.innerText.trim() === 'secret')")
        .await;
    assert!(last_command(&demo).contains("expected_privacy: Encrypted"));

    // The key changes while the user writes.
    b.click_css("#composer").await;
    b.insert("ne doit pas partir").await;
    demo.change_channel("bob", |c| {
        c.security.state = EncryptionState::KeyChanged;
        c.security.trust = Trust::KeyChanged;
        c.security.block = Some(SendBlock::KeyChanged {
            users: vec![user("bob")],
        });
    });
    b.wait_text("La clé de sécurité de Bob Marin a changé")
        .await;
    b.wait_text("Envoi bloqué").await;
    let before = demo.state().log.len();
    b.key("Enter").await;
    b.wait("document.querySelector('.send').disabled").await;
    assert!(
        !demo.state().log[before..]
            .iter()
            .any(|c| matches!(c, Command::SendMessage { .. }))
    );
    b.screenshot("key-changed").await;
    // The first choice is the comparison, not "continue".
    assert_eq!(
        b.eval("document.querySelector('.notice.danger .button').innerText")
            .await,
        "Numéro de sécurité"
    );
    b.click("Numéro de sécurité").await;
    b.wait("document.querySelectorAll('.safety-digits span').length === 12")
        .await;
    b.screenshot("safety-number").await;
    b.key("Escape").await;
    b.click("Accepter la nouvelle clé sans la vérifier").await;
    b.click("Confirmer").await;
    b.wait_text("Chiffré, non vérifié").await;
    no_problem(b);
}

#[tokio::test]
async fn a_stale_page_never_sends_in_clear() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("part en clair").await;
    // The program is encrypted, but the event has not reached the page.
    demo.state()
        .channels
        .get_mut(&channel("alice"))
        .unwrap()
        .security
        .state = EncryptionState::Encrypted;
    b.click_css("#composer").await;
    b.insert("texte gardé").await;
    b.key("Enter").await;
    b.wait_text("L'état du chiffrement a changé. Rien n'est parti.")
        .await;
    b.wait("document.querySelector('#composer').value === 'texte gardé'")
        .await;
}

#[tokio::test]
async fn i9_reading_and_receiving_write_nothing() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    let before = demo.state().log.len();
    demo.change_channel("alice", |c| c.unread = true);
    let now = b.eval("Date.now()").await.as_f64().unwrap() as i64;
    demo.receive(message("new", "alice", "alice", now, "Tu es là ?"));
    demo.change_channel("alice", |c| {
        c.security.state = EncryptionState::OfferReceived;
    });
    b.wait_text("Tu es là ?").await;
    b.wait_text("propose de chiffrer cette conversation").await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let after = demo.state().log[before..].to_vec();
    assert!(after.is_empty(), "{after:?}");
    // The read mark leaves with the next action of the user.
    b.click_css("#composer").await;
    for _ in 0..100 {
        let log = demo.state().log[before..].to_vec();
        if log.iter().any(|c| matches!(c, Command::MarkRead { .. })) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no read mark");
}

#[tokio::test]
async fn servers_and_long_histories() {
    let (_demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Club des Galets").await;
    b.wait_text("Message numéro 119").await;
    // The view starts at the end.
    b.wait("(() => { const t = document.querySelector('.timeline'); return t.scrollHeight - t.scrollTop - t.clientHeight < 5; })()")
        .await;
    b.wait_text("Membres (4)").await;
    // The deceptive name is cleaned and marked.
    b.wait("document.querySelectorAll('.members .suspicious').length === 1")
        .await;
    b.screenshot("server-light").await;
    // Going up loads the rest and keeps the place of the reader.
    b.eval("document.querySelector('.timeline').scrollTop = 0")
        .await;
    b.wait("document.querySelector('.timeline').innerText.includes('Message numéro 20')")
        .await;
    b.wait("document.querySelector('.timeline').scrollTop > 500")
        .await;
    b.click("Vocal").await;
    b.wait_text("TSStoat ne gère pas les appels").await;
    b.click("Réglages du serveur").await;
    b.click("Rôles").await;
    b.wait_text("Nouveau rôle").await;
    b.screenshot("server-settings").await;
    b.key("Escape").await;
    no_problem(b);
}

#[tokio::test]
async fn links_show_their_real_address() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    let now = b.eval("Date.now()").await.as_f64().unwrap() as i64;
    // A Cyrillic letter in the host name.
    let text = "[ma banque](https://b\u{0430}nque.example/x)";
    demo.receive(message("new", "alice", "alice", now, text));
    b.click("ma banque").await;
    b.wait_text("https://xn--bnque-4ve.example/x").await;
    b.wait("document.querySelector('dialog a').rel === 'noopener noreferrer'")
        .await;
    no_problem(b);
}

#[tokio::test]
async fn files_go_through_the_program() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    b.choose_file(".composer input[type=file]", "été 100%.txt", "contenu")
        .await;
    b.wait("!document.querySelector('.send').disabled").await;
    b.click("Envoyer").await;
    b.wait_text("envoi.txt").await;
    let uploads = demo.state().uploads.clone();
    assert_eq!(uploads[0].0, "été 100%.txt");
    assert_eq!(&uploads[0].1[..], b"contenu");
    no_problem(b);
}

#[tokio::test]
async fn lock_empties_the_page() {
    let (_demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    assert_eq!(
        b.eval("document.documentElement.outerHTML.includes('samedi')")
            .await,
        false
    );
    b.fill("Phrase secrète", "fausse phrase").await;
    b.key("Enter").await;
    b.wait_text("Phrase secrète incorrecte.").await;
    b.screenshot("locked").await;
    b.fill("Phrase secrète", PASSPHRASE).await;
    b.key("Enter").await;
    b.wait_text("Sortie kayak").await;
}

#[tokio::test]
async fn language_theme_and_small_screen() {
    let (_demo, _launcher, mut browser) = signed_in(400, 800).await;
    let b = &mut browser;
    b.click("Menu").await;
    b.click("Réglages").await;
    b.wait("document.querySelectorAll('dialog select').length === 2")
        .await;
    b.eval("(() => { const s = document.querySelectorAll('dialog select'); s[1].value = 'dark'; s[1].dispatchEvent(new Event('change')); })()").await;
    b.wait("document.documentElement.dataset.theme === 'dark'")
        .await;
    b.eval("(() => { const s = document.querySelectorAll('dialog select'); s[0].value = 'en'; s[0].dispatchEvent(new Event('change')); })()").await;
    b.wait_text("Settings").await;
    b.wait("document.documentElement.lang === 'en'").await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    b.click("Bob Marin").await;
    b.wait_text("The next message is encrypted.").await;
    b.wait("document.documentElement.scrollWidth <= 400").await;
    b.screenshot("small-dark").await;
    b.resize(1280, 800).await;
    b.wait_text("Encrypted and verified").await;
    b.screenshot("encrypted-dark").await;
    no_problem(b);
}
