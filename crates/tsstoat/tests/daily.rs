//! A day with the real program: Chromium, the local server, the vault and the
//! client, against the simulated Stoat server.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../tss-web/tests/support/browser.rs"]
#[allow(dead_code)]
mod browser;

use std::sync::Arc;

use browser::Browser;
use tss_mock::{MockServer, Options, SocksProxy, TestUser, Trap, totp_code};
use tss_store::Profile;
use tss_web::LocalServer;
use tsstoat::backend::RealBackend;

/// Its spoken name can say more, such as "unread".
const GALETS: &str = ".rail [title='Club des Galets']";
const PASSPHRASE: &str = "velours-cactus-orbite-lundi";

struct Day {
    mock: MockServer,
    bob: TestUser,
    browser: Browser,
    base: tempfile::TempDir,
}

/// Starts the program of a person, up to the form of the account.
async fn install(mock: &MockServer, width: u32) -> (Browser, tempfile::TempDir) {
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

    let mut browser = Browser::start(width, 800).await;
    browser.open(&url).await;
    browser.click("J'ai lu ces limites").await;
    browser.fill("Phrase secrète", PASSPHRASE).await;
    browser.fill("Répète la phrase secrète", PASSPHRASE).await;
    browser.click("Créer le coffre").await;
    browser.wait_text("Connecte ton compte Stoat").await;
    (browser, base)
}

async fn sign_in(b: &mut Browser, user: &TestUser) {
    b.fill("E-mail", &user.email).await;
    b.fill("Mot de passe", &user.password).await;
    b.click("Se connecter").await;
}

/// A person in front of the conversations.
async fn person(mock: &MockServer, user: &TestUser) -> (Browser, tempfile::TempDir) {
    let (mut browser, base) = install(mock, 1200).await;
    sign_in(&mut browser, user).await;
    online(&mut browser).await;
    (browser, base)
}

/// The instance has answered: the lists are the real ones.
async fn online(b: &mut Browser) {
    b.wait("document.querySelector('.panel') && !document.querySelector('.banner')")
        .await;
}

fn finish(mock: &MockServer, browsers: &[&Browser]) {
    for browser in browsers {
        assert!(browser.problems.is_empty(), "{:#?}", browser.problems);
    }
    mock.assert_no_violation();
}

/// Creates the vault and signs in, through the interface only.
async fn morning() -> Day {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let (mut browser, base) = person(&mock, &alice).await;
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
}

fn files_contain(base: &tempfile::TempDir, needle: &[u8]) -> bool {
    std::fs::read_dir(base.path().join("profile-test"))
        .unwrap()
        .any(|file| {
            let path = file.unwrap().path();
            // Windows lets nobody read the lock file while the program runs. It is empty.
            if path.ends_with("lock") {
                assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
                return false;
            }
            let content = std::fs::read(path).unwrap();
            content.windows(needle.len()).any(|part| part == needle)
        })
}

/// The user chooses Tor in the first form, before the program contacts anything.
#[tokio::test(flavor = "multi_thread")]
async fn i10_tor_is_chosen_before_the_first_connection() {
    let trap = Trap::start().await.unwrap();
    let mock = MockServer::start(Options {
        announced_port: Some(trap.port()),
        ..Options::default()
    })
    .await
    .unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    let (mut browser, _base) = install(&mock, 1200).await;
    let b = &mut browser;
    b.wait_text("L'instance voit ton adresse IP.").await;
    choose_route(b, "tor").await;
    b.wait_text("Il ne repasse jamais en connexion directe.")
        .await;
    b.wait("[...document.querySelectorAll('input')].some(i => i.value === '127.0.0.1:9050')")
        .await;
    b.screenshot("tor-first-connection").await;

    // A wrong address stops the sign-in.
    b.fill("Adresse IP et port du proxy", "proxy.example.org:9050")
        .await;
    sign_in(b, &alice).await;
    b.wait_text("Donne une adresse IP et un port").await;
    // The browser reports the refused request.
    b.problems
        .retain(|problem| !problem.contains("400 (Bad Request)"));

    b.fill("Adresse IP et port du proxy", &proxy.address().to_string())
        .await;
    sign_in(b, &alice).await;
    online(b).await;

    // A link leaves TSStoat, so the user must know that the proxy does not cover it.
    b.click("Écrire un message").await;
    b.wait_text("Le prochain message part en clair").await;
    b.click_css("#composer").await;
    b.insert("https://example.org/kayak").await;
    b.key("Enter").await;
    b.click("https://example.org/kayak").await;
    b.wait_text("Il n'utilise pas le proxy de TSStoat").await;
    b.screenshot("tor-link").await;
    b.key("Escape").await;

    // The settings show the route. A change locks the vault.
    b.click("Réglages").await;
    b.click("Réseau").await;
    b.wait_text("Un changement verrouille le coffre").await;
    b.wait("document.querySelector('dialog select').value === 'tor'")
        .await;
    b.screenshot("tor-settings").await;
    choose_route(b, "socks5").await;
    b.click("Enregistrer").await;
    b.wait_text("Coffre verrouillé").await;
    b.fill("Phrase secrète", PASSPHRASE).await;
    b.key("Enter").await;
    online(b).await;

    assert_eq!(trap.visits(), 0, "a connection avoided the proxy");
    let visits = proxy.visits();
    assert!(visits.iter().all(|visit| visit.by_name));
    assert!(visits[0].user.is_some() && visits.last().unwrap().user.is_none());
    finish(&mock, &[&browser]);
}

/// The settings of the account use the route too, also when the proxy is down.
#[tokio::test(flavor = "multi_thread")]
async fn i10_the_account_settings_go_through_the_proxy() {
    let trap = Trap::start().await.unwrap();
    let mock = MockServer::start(Options {
        announced_port: Some(trap.port()),
        ..Options::default()
    })
    .await
    .unwrap();
    let alice = mock.create_user("alice");
    let proxy = SocksProxy::start(0, mock.address()).await.unwrap();
    let (mut browser, _base) = install(&mock, 1200).await;
    let b = &mut browser;
    choose_route(b, "tor").await;
    b.fill("Adresse IP et port du proxy", &proxy.address().to_string())
        .await;
    b.screenshot("together-sign-in").await;
    assert_eq!(b.accessibility().await, Vec::<String>::new());
    sign_in(b, &alice).await;
    online(b).await;

    b.click("Réglages").await;
    b.click("Compte Stoat").await;
    b.wait_text("a***@example.org").await;
    b.screenshot("together-account").await;
    assert_eq!(b.accessibility().await, Vec::<String>::new());
    b.click("Changer le nom").await;
    b.fill("Nouveau nom d'utilisateur", "alicia").await;
    b.fill("Mot de passe Stoat actuel", &alice.password).await;
    b.click("Confirmer").await;
    b.wait("document.querySelector('.me').innerText.includes('alicia')")
        .await;

    proxy.stop().await;
    let changes = || calls(&mock, "PATCH /auth/account/change/password");
    b.click("Changer le mot de passe").await;
    b.fill("Mot de passe Stoat actuel", &alice.password).await;
    let new = "seven grey pebbles";
    b.fill("Nouveau mot de passe Stoat", new).await;
    b.fill("Nouveau mot de passe, encore une fois", new).await;
    b.click("Confirmer").await;
    b.wait_text("La connexion par le proxy a échoué").await;
    b.screenshot("together-proxy-down").await;

    assert_eq!(changes(), 0);
    assert_eq!(trap.visits(), 0, "a connection avoided the proxy");
    mock.assert_no_violation();
}

async fn choose_route(b: &mut Browser, route: &str) {
    b.wait("document.querySelector('select')").await;
    b.eval(&format!("(() => {{ const s = document.querySelector('dialog select') ?? document.querySelector('select'); s.value = '{route}'; s.dispatchEvent(new Event('change')); }})()")).await;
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
    // The page can say that a message is read just when the vault closes.
    b.problems.retain(|problem| {
        !(problem.contains("409 (Conflict)") && problem.contains("/api/command"))
    });
    assert!(b.problems.is_empty(), "{:#?}", b.problems);
    assert!(!files_contain(&day.base, b"LOUTRE-7421"));
    day.mock.assert_no_violation();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_factor_and_the_sessions() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let alice = mock.create_user("alice");
    let secret = mock.enable_totp(&alice);
    mock.create_session(&alice);
    let (mut browser, base) = install(&mock, 1200).await;
    let b = &mut browser;

    b.fill("E-mail", &alice.email).await;
    b.fill("Mot de passe", "wrong password").await;
    b.click("Se connecter").await;
    b.wait_text("E-mail, mot de passe ou jeton incorrect.")
        .await;
    b.fill("Mot de passe", &alice.password).await;
    b.click("Se connecter").await;
    b.wait_text("Vérification en deux étapes").await;
    b.fill("Code de l'application", "000000").await;
    b.click("Se connecter").await;
    b.wait_text("Code incorrect.").await;
    b.fill("Code de l'application", &totp_code(&secret)).await;
    b.click("Se connecter").await;
    online(b).await;

    // Another session closes only with a proof.
    b.click("Réglages").await;
    b.click("Sessions Stoat").await;
    b.wait_text("session actuelle").await;
    b.click("Révoquer").await;
    b.wait_text("Stoat demande une preuve").await;
    b.eval("(() => { const s = document.querySelector('dialog select'); s.value = [...s.options].find(o => o.text === \"Code de l'application\").value; s.dispatchEvent(new Event('change')); })()")
        .await;
    b.fill("Code de l'application", &totp_code(&secret)).await;
    b.click("Confirmer").await;
    b.wait(
        "![...document.querySelectorAll('dialog button')].some(e => e.innerText === 'Révoquer')",
    )
    .await;

    // Log out, then come back with a session token.
    b.click("Se déconnecter").await;
    b.wait_text("Connecte ton compte Stoat").await;
    b.click("Utiliser un jeton de session").await;
    let token = mock.create_session(&alice);
    b.fill("Jeton de session", &token).await;
    b.click("Se connecter").await;
    online(b).await;
    for secret in [&token, &secret, &alice.password] {
        assert!(!files_contain(&base, secret.as_bytes()));
    }
    mock.assert_no_violation();
}

#[tokio::test(flavor = "multi_thread")]
async fn two_people_become_friends() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    let ((mut a, _a), (mut b, _b)) = tokio::join!(person(&mock, &alice), person(&mock, &bob));
    a.wait_text("Aucune conversation. Ajoute un ami").await;

    a.fill("Nom d'utilisateur complet (nom#0000)", "bob#0001")
        .await;
    a.click("Envoyer une demande").await;
    a.wait_text("Demandes envoyées (1)").await;
    b.wait_text("Demandes reçues (1)").await;
    b.click("Accepter").await;
    b.wait_text("Mes amis (1)").await;
    a.wait_text("Mes amis (1)").await;

    // A group of the two, then one leaves.
    a.click("Nouveau groupe").await;
    a.fill("Nom du groupe", "Sortie kayak").await;
    a.click_css("dialog .choices input").await;
    a.click("Créer").await;
    a.wait_text("Membres (2)").await;
    b.click("Sortie kayak").await;
    b.wait_text("Aucun message ici.").await;
    b.click_css("#composer").await;
    b.insert("Je viens").await;
    b.key("Enter").await;
    a.wait_text("Je viens").await;
    b.click("Réglages du salon").await;
    b.click("Quitter le groupe").await;
    b.click("Confirmer").await;
    b.wait("!document.querySelector('.panel').textContent.includes('Sortie kayak')")
        .await;
    a.wait_text("est parti").await;

    // Block, then change of mind.
    a.click("Amis").await;
    a.click("bob").await;
    a.click("Bloquer").await;
    a.click("Confirmer").await;
    a.wait_text("Personnes bloquées (1)").await;
    b.wait("!document.body.innerText.includes('Mes amis (1)')")
        .await;
    a.click("Débloquer").await;
    a.wait("!document.body.innerText.includes('Personnes bloquées')")
        .await;
    finish(&mock, &[&a, &b]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_from_its_creation_to_a_ban() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    let ((mut a, _a), (mut b, _b)) = tokio::join!(person(&mock, &alice), person(&mock, &bob));

    a.click("Ajouter un serveur").await;
    a.fill("Nom", "Club des Galets").await;
    a.click("Créer").await;
    a.wait("!document.querySelector('dialog')").await;
    a.click_css(GALETS).await;
    a.click("Nouveau salon").await;
    a.fill("Nom", "sorties").await;
    a.click("Créer").await;
    a.wait("document.querySelector('h1').innerText.includes('sorties')")
        .await;
    // Nobody can believe that a server channel is private.
    a.wait_text("Le prochain message part en clair").await;

    // An invite brings Bob.
    a.click("Réglages du salon").await;
    a.click("Créer une invitation").await;
    let code = a
        .wait("document.querySelector('dialog code')?.innerText")
        .await;
    a.key("Escape").await;
    b.click("Ajouter un serveur").await;
    b.fill("Code ou lien d'invitation", code.as_str().unwrap())
        .await;
    b.click("Voir").await;
    b.click("Rejoindre").await;
    b.wait("!document.querySelector('dialog')").await;
    b.click_css(GALETS).await;
    b.click("sorties").await;
    b.click_css("#composer").await;
    b.insert("Salut @tous").await;
    b.key("Enter").await;
    a.wait_text("Salut @tous").await;
    a.wait_text("Membres (2)").await;
    a.tool("Épingler").await;
    a.click("Messages épinglés").await;
    a.wait("document.querySelector('.results')?.innerText.includes('Salut @tous')")
        .await;
    a.key("Escape").await;
    a.wait("!document.querySelector('dialog')").await;

    // A role, given to Bob.
    a.click("Réglages du serveur").await;
    a.click("Rôles").await;
    a.fill("Nouveau rôle", "Guide").await;
    a.click("Créer").await;
    a.wait_text("Permissions · Guide").await;
    a.screenshot("real-roles").await;
    a.key("Escape").await;
    a.wait("!document.querySelector('dialog')").await;
    member(&mut a, "bob").await;
    a.click_css("dialog .choices input").await;
    a.click_css("dialog .choices .button").await;
    a.wait_text("Fait").await;
    a.fill("Surnom", "Bob le guide").await;
    a.click("Enregistrer").await;
    a.key("Escape").await;
    a.wait("document.querySelector('.members').innerText.includes('Bob le guide')")
        .await;

    // Bob cannot write during the timeout.
    member(&mut a, "Bob le guide").await;
    a.click("Exclure temporairement").await;
    b.wait_text("Tu n'as pas la permission d'écrire ici.").await;
    a.click("Lever l'exclusion").await;
    b.wait("document.querySelector('#composer')").await;

    // Alice deletes his message, then bans him, then forgives.
    a.key("Escape").await;
    a.wait("!document.querySelector('dialog')").await;
    b.click_css("#composer").await;
    b.insert("Un mot de trop").await;
    b.key("Enter").await;
    a.wait_text("Un mot de trop").await;
    a.tool("Supprimer").await;
    a.click("Confirmer").await;
    b.wait("!document.body.innerText.includes('Un mot de trop')")
        .await;
    member(&mut a, "Bob le guide").await;
    a.fill("Raison", "test du bannissement").await;
    a.click("Bannir").await;
    a.click("Confirmer").await;
    b.wait("!document.querySelector('.rail [title=\"Club des Galets\"]')")
        .await;
    a.wait_text("Membres (1)").await;
    a.click("Réglages du serveur").await;
    a.click("Bannissements").await;
    a.wait_text("test du bannissement").await;
    a.click("Lever le bannissement").await;
    a.wait("!document.querySelector('dialog').innerText.includes('test du bannissement')")
        .await;
    a.click("Invitations").await;
    a.wait_text(code.as_str().unwrap()).await;
    finish(&mock, &[&a, &b]);
}

/// One pixel. Each byte is ASCII, so a text of the page can hold it.
const GIF: &str = "GIF89a\u{1}\0\u{1}\0\0\0\0,\0\0\0\0\u{1}\0\u{1}\0\0\u{2}\u{2}D\u{1}\0;";

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_looks_after_a_server() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.change_policy(&alice);
    let (mut browser, _base) = person(&mock, &alice).await;
    let b = &mut browser;

    // The new terms wait for a click.
    b.wait_text("L'instance change ses conditions.").await;
    b.screenshot("real-policy").await;
    assert_eq!(calls(&mock, "POST /policy/acknowledge"), 0);
    b.click("J'ai lu et j'accepte").await;
    b.wait("!document.body.innerText.includes(\"L'instance change ses conditions.\")")
        .await;
    assert_eq!(calls(&mock, "POST /policy/acknowledge"), 1);

    b.click("Ajouter un serveur").await;
    b.fill("Nom", "Club des Galets").await;
    b.click("Créer").await;
    b.wait("!document.querySelector('dialog')").await;
    b.click_css(GALETS).await;
    for name in ["sorties", "bricolage"] {
        b.click("Nouveau salon").await;
        b.fill("Nom", name).await;
        b.click("Créer").await;
        b.wait(&format!(
            "document.querySelector('h1').innerText.includes('{name}')"
        ))
        .await;
    }

    // Three messages: two leave together.
    for text in ["un", "deux", "trois"] {
        b.click_css("#composer").await;
        b.insert(text).await;
        b.key("Enter").await;
        b.wait(&format!("{TEXTS}.includes('{text}')")).await;
        b.wait("!document.querySelector('.delivery')").await;
    }
    let channel = mock
        .records()
        .iter()
        .rfind(|record| record.operation == "POST /channels/{target}/messages")
        .map(|record| record.path.split('/').nth(2).unwrap().to_owned())
        .unwrap();
    b.tool("Sélectionner").await;
    b.wait_text("Messages sélectionnés : 1").await;
    b.eval("document.querySelectorAll('.message .choose')[1].click()")
        .await;
    b.wait_text("Messages sélectionnés : 2").await;
    b.screenshot("real-selection").await;
    b.click("Supprimer la sélection").await;
    b.wait_text("Supprimer ces messages pour tout le monde ? Nombre : 2")
        .await;
    b.click("Confirmer").await;
    b.wait(&format!("{TEXTS}.join() === 'un'")).await;
    b.wait("!document.querySelector('.chosen-bar, .choose')")
        .await;

    b.tool("Réagir").await;
    b.click("🦦").await;
    b.wait("document.querySelector('.reaction')").await;
    b.tool("Retirer toutes les réactions").await;
    b.click("Confirmer").await;
    b.wait("!document.querySelector('.reaction')").await;

    // Messages in a channel that is not on the screen.
    b.click("sorties").await;
    b.wait("document.querySelector('h1').innerText.includes('sorties')")
        .await;
    mock.post(&channel, &bob.id, "un marteau ?");
    b.click("Marquer tout le serveur comme lu").await;
    b.wait("!document.querySelector('.side .dot')").await;

    b.click("Réglages du serveur").await;
    b.click("Émojis").await;
    b.fill("Nom du nouvel émoji", "Loutre!").await;
    b.choose_file("dialog input[type=file]", "loutre.gif", GIF)
        .await;
    // The error is above the dialog, not behind it.
    b.wait("(() => { const r = document.querySelector('.toast.error')?.getBoundingClientRect(); return r && !!document.elementFromPoint(r.x + 20, r.y + r.height / 2)?.closest('.toast'); })()")
        .await;
    b.fill("Nom du nouvel émoji", "loutre").await;
    b.choose_file("dialog input[type=file]", "loutre.gif", GIF)
        .await;
    b.wait("document.querySelector('dialog .lines img.emoji')?.alt === ':loutre:'")
        .await;
    b.screenshot("real-emojis").await;
    b.fill("Nom", "castor").await;
    b.click("Enregistrer").await;
    b.wait("document.querySelector('dialog .lines img.emoji')?.alt === ':castor:'")
        .await;

    b.click("Rôles").await;
    for name in ["Guide", "Capitaine"] {
        b.fill("Nouveau rôle", name).await;
        b.click("Créer").await;
        b.wait_text(&format!("Permissions · {name}")).await;
    }
    let roles = "[...document.querySelectorAll('dialog .role summary')].map(e => e.innerText.split(' · ')[1]).join()";
    let before = b.eval(roles).await;
    b.click("Descendre ce rôle").await;
    b.wait(&format!("{roles} !== {before}")).await;
    let after = b.eval(roles).await;
    b.click("Monter ce rôle").await;
    b.wait(&format!("{roles} === {before}")).await;
    assert_ne!(before, after);

    b.click("Journal").await;
    b.wait_text("Rôle créé").await;
    b.wait_text("Messages supprimés ensemble").await;
    b.wait_text("Émoji ajouté").await;
    b.screenshot("real-audit-log").await;

    b.click("Émojis").await;
    b.click("Supprimer").await;
    b.click("Confirmer").await;
    b.click("Réglages du serveur").await;
    b.click("Émojis").await;
    b.wait("!document.querySelector('dialog img.emoji')").await;
    finish(&mock, &[b]);
}

const TEXTS: &str = "[...document.querySelectorAll('.message .text')].map(e => e.innerText.trim())";

fn calls(mock: &MockServer, operation: &str) -> usize {
    let records = mock.records();
    records.iter().filter(|r| r.operation == operation).count()
}

/// Opens the tools of a member of the server.
async fn member(b: &mut Browser, name: &str) {
    let find = format!(
        "[...document.querySelectorAll('.members button')].findIndex(e => e.innerText.includes('{name}'))"
    );
    // The end of a former dialog arrives late, and would close the new one.
    b.wait("!document.querySelector('dialog')").await;
    b.wait(&format!("{find} >= 0")).await;
    let index = b.eval(&find).await.as_u64().unwrap();
    b.eval(&format!(
        "document.querySelectorAll('.members button')[{index}].click()"
    ))
    .await;
    b.wait("document.querySelector('dialog .choices, dialog .profile-head')")
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn search_and_settings() {
    let mut day = morning().await;
    let b = &mut day.browser;
    b.click("Écrire un message").await;
    b.wait_text("Le prochain message part en clair").await;
    for text in ["Rendez-vous au ponton", "Prends la carte"] {
        b.click_css("#composer").await;
        b.insert(text).await;
        b.key("Enter").await;
        b.wait_text(text).await;
        b.wait("!document.querySelector('.delivery')").await;
    }
    // The search on this computer tells nothing to the instance.
    b.click("Rechercher").await;
    b.fill("Rechercher", "ponton").await;
    b.key("Enter").await;
    b.wait("document.querySelector('.results')?.innerText.includes('Rendez-vous au ponton')")
        .await;
    let searched = |mock: &MockServer| {
        mock.records()
            .iter()
            .filter(|r| r.operation.ends_with("/search"))
            .count()
    };
    assert_eq!(searched(&day.mock), 0);
    b.click("Chercher aussi sur l'instance (elle voit ta recherche)")
        .await;
    while searched(&day.mock) == 0 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;

    // The profile goes to the instance, the settings stay here.
    b.click("Réglages").await;
    b.click("Mon profil").await;
    b.fill("Nom affiché", "Alice des Galets").await;
    b.click("Enregistrer").await;
    b.wait("document.querySelector('.me').innerText.includes('Alice des Galets')")
        .await;
    b.click("Général").await;
    b.eval("(() => { const s = document.querySelectorAll('dialog select'); s[0].value = 'en'; s[0].dispatchEvent(new Event('change')); })()")
        .await;
    b.wait_text("Settings").await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    b.click("Lock").await;
    b.wait_text("Vault locked").await;
    b.fill("Passphrase", PASSPHRASE).await;
    b.click("Unlock").await;
    b.wait("document.querySelector('.me')?.innerText.includes('Alice des Galets')")
        .await;
    finish(&day.mock, &[&day.browser]);
}

/// Goes to a control with the Tab key alone.
async fn tab_to(b: &mut Browser, name: &str) {
    for _ in 0..80 {
        b.key("Tab").await;
        let focus = b
            .eval("(() => { const e = document.activeElement; return e === document.body ? '' : e.getAttribute('aria-label') ?? e.innerText; })()")
            .await;
        if focus
            .as_str()
            .is_some_and(|text| text.lines().any(|line| line.trim() == name))
        {
            // The person sees where they are.
            assert_ne!(
                b.eval("getComputedStyle(document.activeElement).outlineStyle")
                    .await,
                "none"
            );
            return;
        }
    }
    panic!("the Tab key never reaches {name}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_with_the_keyboard_alone_on_a_small_screen() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let (mut browser, _base) = install(&mock, 400).await;
    let b = &mut browser;
    sign_in(b, &alice).await;
    b.wait_text("Mes amis (1)").await;
    tab_to(b, "Écrire un message").await;
    b.key("Enter").await;
    b.wait_text("Le prochain message part en clair").await;
    b.wait("document.activeElement.id === 'messages'").await;
    tab_to(b, "Message pour bob").await;
    b.insert("Sans souris").await;
    b.key("Enter").await;
    b.wait(
        "[...document.querySelectorAll('.message')].some(e => e.innerText.includes('Sans souris'))",
    )
    .await;
    b.wait("document.documentElement.scrollWidth <= 400").await;

    // The drawer, a dialog, and back.
    tab_to(b, "Menu").await;
    b.key("Enter").await;
    tab_to(b, "Réglages").await;
    b.key("Enter").await;
    b.wait("document.querySelector('dialog')").await;
    tab_to(b, "À propos").await;
    b.key("Enter").await;
    b.wait_text("Code source (AGPL-3.0)").await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    b.wait("document.activeElement.ariaLabel === 'Réglages'")
        .await;
    b.key("Enter").await;
    tab_to(b, "Fermer").await;
    b.key("Enter").await;
    b.wait("!document.querySelector('dialog')").await;
    b.wait("document.activeElement.ariaLabel === 'Réglages'")
        .await;
    finish(&mock, &[&browser]);
}

async fn write(b: &mut Browser, text: &str) {
    b.wait("document.querySelector('#composer')").await;
    b.click_css("#composer").await;
    b.insert(text).await;
    b.key("Enter").await;
    b.wait("document.querySelector('#composer').value === ''")
        .await;
}

/// A line of the conversation contains this text, and it is on Stoat.
async fn read(b: &mut Browser, text: &str) {
    b.wait(&format!(
        "[...document.querySelectorAll('.message')].some(e => e.innerText.includes('{text}'))"
    ))
    .await;
}

/// Clicks an order of the panel "Who can read?". The window of these tests is
/// narrow, so the badge of the header opens the panel first.
async fn from_readers(b: &mut Browser, order: &str) {
    b.click_css("#readers-button").await;
    b.click(order).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn i2_two_people_encrypt_their_conversation_with_clicks() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let ((mut a, base_a), (mut b, base_b)) =
        tokio::join!(person(&mock, &alice), person(&mock, &bob));
    a.click("Écrire un message").await;
    a.wait_text("Le prochain message part en clair").await;
    from_readers(&mut a, "Activer le chiffrement").await;
    a.wait_text("Offre de chiffrement envoyée").await;

    b.wait("document.querySelector('.panel')?.textContent.includes('alice')")
        .await;
    b.click("Écrire un message").await;
    b.wait_text("alice propose de chiffrer cette conversation")
        .await;
    b.screenshot("real-offer").await;
    b.click("Accepter").await;
    for page in [&mut a, &mut b] {
        page.wait_text("Le prochain message part chiffré").await;
        page.wait_text("Chiffré, non vérifié").await;
    }

    write(&mut a, "Rendez-vous LOUTRE-9001 *au ponton*").await;
    read(&mut b, "LOUTRE-9001").await;
    write(&mut b, "Parfait, LOUTRE-9002").await;
    read(&mut a, "LOUTRE-9002").await;
    a.choose_file(
        ".composer input[type=file]",
        "LOUTRE-plan.txt",
        "LOUTRE-9003",
    )
    .await;
    a.wait("!document.querySelector('.send').disabled").await;
    a.click("Envoyer").await;
    read(&mut b, "LOUTRE-plan.txt").await;
    b.screenshot("real-encrypted").await;

    // Both see the same number, and mark it.
    let mut digits = Vec::new();
    for page in [&mut a, &mut b] {
        from_readers(page, "Numéro de sécurité").await;
        page.wait("document.querySelector('dialog .safety-digits')")
            .await;
        digits.push(
            page.eval(
                "document.querySelector('dialog .safety-digits').innerText.replace(/\\D/g, '')",
            )
            .await,
        );
    }
    assert_eq!(digits[0].as_str().unwrap().len(), 60);
    assert_eq!(digits[0], digits[1]);
    a.screenshot("real-safety").await;
    a.click("Marquer comme vérifié").await;
    a.wait_text("Chiffré et vérifié").await;

    // Neither the server nor the disks have any text.
    assert!(!mock.has_received(b"LOUTRE"));
    for base in [&base_a, &base_b] {
        assert!(!files_contain(base, b"LOUTRE"));
    }
    finish(&mock, &[&a, &b]);
}

/// Chooses an option of a list, found by the text of its label.
async fn choose(b: &mut Browser, label: &str, option: &str) {
    let script = format!(
        "(() => {{
            const field = [...document.querySelectorAll('dialog .field')].find(f => f.querySelector('span').innerText === {label:?});
            const list = field?.querySelector('select');
            const wanted = [...list?.options ?? []].find(o => o.text === {option:?});
            if (!wanted) return false;
            list.value = wanted.value;
            list.dispatchEvent(new Event('change'));
            return true;
        }})()"
    );
    b.wait(&script).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn notifications_follow_the_rules() {
    let mut day = morning().await;
    let b = &mut day.browser;
    b.click("Écrire un message").await;
    write(b, "Bonjour").await;
    while !day.mock.has_received(b"Bonjour") {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let channel = day.channel();
    let b = &mut day.browser;
    // The browser has no screen: it only counts what it would show.
    b.eval(
        "window.shown = [];
        document.hasFocus = () => false;
        window.Notification = class {
            static requestPermission() { return Promise.resolve('granted'); }
            constructor(title, options) { shown.push(title + '|' + (options?.body ?? '')); }
        }; 0",
    )
    .await;
    b.click("Réglages").await;
    b.click("Notifications du système").await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    // A box changes at once. A new dialog shows what the program saved.
    b.click("Réglages").await;
    b.wait("[...document.querySelectorAll('dialog .toggle')].find(t => t.innerText.includes('Notifications du système')).querySelector('input').checked")
        .await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;

    day.mock.post(&channel, &day.bob.id, "premier");
    let b = &mut day.browser;
    read(b, "premier").await;
    // The name and the text stay out of the system.
    assert_eq!(b.eval("shown.join()").await, "Nouveau message|");

    b.click("Réglages du salon").await;
    choose(b, "Silence", "1 heure").await;
    b.wait("[...document.querySelectorAll('dialog option')].some(o => o.selected && o.text.startsWith(\"Jusqu'au \"))")
        .await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    day.mock.post(&channel, &day.bob.id, "deuxième");
    let b = &mut day.browser;
    read(b, "deuxième").await;
    assert_eq!(b.eval("shown.length").await, 1);

    b.click("Réglages du salon").await;
    choose(b, "Silence", "Désactivé").await;
    choose(b, "Me prévenir pour", "Les mentions").await;
    b.wait("[...document.querySelectorAll('dialog option')].filter(o => o.selected).map(o => o.text).join() === 'Les mentions,Désactivé'")
        .await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    day.mock.post(&channel, &day.bob.id, "troisième");
    let b = &mut day.browser;
    read(b, "troisième").await;
    assert_eq!(b.eval("shown.length").await, 1);
    finish(&day.mock, &[&day.browser]);
}
#[tokio::test(flavor = "multi_thread")]
async fn i3_an_encrypted_edit_that_fails_changes_nothing() {
    let mock = MockServer::start(Options::default()).await.unwrap();
    let (alice, bob) = (mock.create_user("alice"), mock.create_user("bob"));
    mock.befriend(&alice, &bob);
    let ((mut a, _a), (mut b, _b)) = tokio::join!(person(&mock, &alice), person(&mock, &bob));
    encrypt(&mut a, &mut b).await;
    write(&mut a, "rendez-vous à midi").await;
    read(&mut b, "rendez-vous à midi").await;

    mock.fail_next(
        "PATCH /channels/{target}/messages/{msg}",
        tss_mock::Fault::Status(403),
    );
    a.tool("Modifier").await;
    a.eval("document.querySelector('#composer').select()").await;
    a.insert("rendez-vous à treize heures").await;
    a.key("Enter").await;
    a.wait_text("Non envoyé").await;
    a.screenshot("real-edit-failed").await;
    a.click("Ne pas envoyer").await;
    a.wait("!document.body.innerText.includes('Non envoyé')")
        .await;
    read(&mut a, "rendez-vous à midi").await;

    // The next one goes through.
    a.tool("Modifier").await;
    a.eval("document.querySelector('#composer').select()").await;
    a.insert("rendez-vous à quinze heures").await;
    a.key("Enter").await;
    read(&mut b, "rendez-vous à quinze heures").await;
    a.tool("Réagir").await;
    a.click("🦦").await;
    b.wait("document.querySelector('.reaction')?.innerText.includes('🦦')")
        .await;
    assert!(!mock.has_received("rendez-vous".as_bytes()));
    mock.assert_no_violation();
}

/// Two people go to their conversation and encrypt it.
async fn encrypt(a: &mut Browser, b: &mut Browser) {
    a.click("Écrire un message").await;
    from_readers(a, "Activer le chiffrement").await;
    a.wait_text("Offre de chiffrement envoyée").await;
    b.wait("document.querySelector('.panel')?.textContent.includes('alice')")
        .await;
    b.click("Écrire un message").await;
    b.click("Accepter").await;
    for page in [a, b] {
        page.wait_text("Le prochain message part chiffré").await;
    }
}
