//! A day in the life of the interface, in a real browser, with the real server
//! and an invented program behind it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;
use support::browser::Browser;
use support::demo::{Demo, PASSPHRASE, PASSWORD, TOTP_KEY, channel, message, server_channel, user};
use tss_ipc::*;
use tss_web::*;

async fn start() -> (Arc<Demo>, Launcher) {
    let server = LocalServer::bind(0).await.unwrap();
    let launcher = server.launcher();
    let demo = Arc::new(Demo::default());
    tokio::spawn(server.serve(Arc::clone(&demo), std::future::pending()));
    (demo, launcher)
}

fn pause(ms: u64) -> tokio::time::Sleep {
    tokio::time::sleep(Duration::from_millis(ms))
}

/// Opens the interface as the program does, and goes to the conversations.
async fn signed_in(width: u32, height: u32) -> (Arc<Demo>, Launcher, Browser) {
    let (demo, launcher) = start().await;
    let browser = sign_in(&launcher, width, height).await;
    (demo, launcher, browser)
}

async fn sign_in(launcher: &Launcher, width: u32, height: u32) -> Browser {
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
    browser
}

fn no_problem(browser: &Browser) {
    assert!(browser.problems.is_empty(), "{:#?}", browser.problems);
}

fn last_command(demo: &Demo) -> String {
    format!("{:?}", demo.state().log.last().unwrap())
}

#[tokio::test]
async fn the_launch_file_opens_the_first_screen() {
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
    browser.new_tab().await;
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
    // The button is gone, and the keyboard is not lost.
    b.wait("document.activeElement.id === 'readers'").await;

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
            changes: vec![KeyChange {
                user: user("bob"),
                key: KeyRef::new("key-1").unwrap(),
            }],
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

/// What the interface must say and offer for each reason to block. This `match`
/// does not compile when a reason has no line here.
fn told(block: &SendBlock) -> (EncryptionState, &'static str, &'static str, &'static str) {
    /// Only the instance or the program can end these ones.
    const NO_WAY_OUT: &str = "";
    use EncryptionState::*;
    match block {
        SendBlock::KeyChanged { .. } => (
            KeyChanged,
            "La clé de sécurité de Bob Marin a changé. L'envoi est bloqué.",
            "Numéro de sécurité",
            "GetSafetyNumber",
        ),
        SendBlock::NewMembers { .. } => (
            Encrypted,
            "Nouveaux membres ou appareils non confirmés. L'envoi est bloqué.",
            "Confirmer ces membres",
            "ConfirmMembers",
        ),
        SendBlock::NeedsRekey => (
            NeedsRekey,
            "La session ne marche plus. Aucun message ne part avant son renouvellement.",
            "Renouveler la session",
            "RenewSession",
        ),
        SendBlock::EncryptedElsewhere => (
            Plain,
            "Tu utilises déjà le chiffrement avec ces personnes",
            "Écrire en clair ici",
            "AllowClear",
        ),
        SendBlock::PersonChanged => (
            Encrypted,
            "Le serveur montre maintenant une autre personne",
            NO_WAY_OUT,
            NO_WAY_OUT,
        ),
        SendBlock::Unavailable => (
            Plain,
            "L'état du chiffrement n'est pas lisible",
            NO_WAY_OUT,
            NO_WAY_OUT,
        ),
    }
}

#[tokio::test]
async fn i4_each_reason_to_block_is_shown_with_its_way_out() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    b.click_css("#composer").await;
    b.insert("ne part pas").await;
    for block in [
        SendBlock::KeyChanged {
            changes: vec![KeyChange {
                user: user("bob"),
                key: KeyRef::new("key-1").unwrap(),
            }],
        },
        SendBlock::NewMembers {
            users: vec![user("alice")],
            list: MembersRef::new("list-1").unwrap(),
        },
        SendBlock::NeedsRekey,
        SendBlock::EncryptedElsewhere,
        SendBlock::PersonChanged,
        SendBlock::Unavailable,
    ] {
        let (state, reason, way_out, command) = told(&block);
        demo.change_channel("bob", |c| {
            c.security.state = state;
            c.security.block = Some(block);
        });
        b.wait_text(reason).await;
        b.wait("document.querySelector('#privacy-state').innerText.includes('Envoi bloqué.')")
            .await;
        b.wait("document.querySelector('.send').disabled").await;
        let before = demo.state().log.len();
        b.click_css("#composer").await;
        b.key("Enter").await;
        if !way_out.is_empty() {
            b.click(way_out).await;
        }
        let sent = loop {
            let log = format!("{:?}", &demo.state().log[before..]);
            if log.contains(command) {
                break log;
            }
            pause(10).await;
        };
        assert!(!sent.contains("SendMessage"), "{sent}");
        if b.eval("!!document.querySelector('dialog')").await == true {
            b.key("Escape").await;
        }
        // The other states of the conversation do not hide the end of the block.
        demo.change_channel("bob", |c| {
            c.security.state = EncryptionState::Encrypted;
            c.security.block = None;
        });
        b.wait("!document.querySelector('.send').disabled").await;
    }
}

#[tokio::test]
async fn only_a_conversation_of_two_can_end_its_encryption() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    demo.change_channel("groupe", |c| {
        c.security.state = EncryptionState::Encrypted;
        c.security.missing_members.clear();
    });
    for (name, expected) in [("Bob Marin", true), ("Sortie kayak", false)] {
        b.click(name).await;
        b.wait_text("Le prochain message part chiffré").await;
        b.click("Réglages du salon").await;
        b.wait("document.querySelector('dialog .button.danger')")
            .await;
        assert_eq!(
            b.eval("document.querySelector('dialog').innerText.includes('Arrêter le chiffrement')")
                .await,
            expected,
            "{name}"
        );
        b.key("Escape").await;
        b.wait("!document.querySelector('dialog')").await;
    }
}

#[tokio::test]
async fn new_terms_and_the_audit_log() {
    let (demo, launcher) = start().await;
    demo.state().policies = vec![PolicyChangeView {
        description: "Nouvelles règles".into(),
        url: "javascript:window.pwned=1".into(),
        effective_at: 1_800_000_000_000,
    }];
    let mut browser = sign_in(&launcher, 1280, 800).await;
    let b = &mut browser;
    b.wait_text("Nouvelles règles").await;
    // The address comes from the instance: the page does not trust it.
    b.click("Lire").await;
    b.wait("document.querySelector('dialog [role=alert]')")
        .await;
    assert_eq!(
        b.eval("!!document.querySelector('dialog a') || !!window.pwned")
            .await,
        false
    );
    b.key("Escape").await;
    b.click("J'ai lu et j'accepte").await;
    b.wait("!document.body.innerText.includes('Nouvelles règles')")
        .await;

    b.click("Club des Galets").await;
    b.click("Réglages du serveur").await;
    b.click("Journal").await;
    b.wait_text("Action non gérée par cette version").await;
    b.click("Entrées plus anciennes").await;
    b.wait("document.querySelectorAll('dialog .results li').length === 6")
        .await;
    b.wait("!document.querySelector('dialog').innerText.includes('Entrées plus anciennes')")
        .await;
    b.wait_text("raison 5").await;
    b.screenshot("audit-log").await;
    no_problem(b);
}

#[tokio::test]
async fn a_message_sent_twice_in_one_moment_still_changes() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    // A slow request keeps the events, and applies them again together: the
    // message gets its two dates in one moment.
    demo.state().answer_delay = Duration::from_millis(700);
    b.click("Messages épinglés").await;
    let at = b.eval("Date.now()").await.as_i64().unwrap();
    demo.receive(message("twice", "alice", "alice", at - 10, "deux dates"));
    demo.emit(Event::Message(Box::new(message(
        "twice",
        "alice",
        "alice",
        at,
        "deux dates",
    ))));
    b.wait_text("deux dates").await;
    pause(1_200).await;
    let mut last = message("twice", "alice", "alice", at, "changé");
    last.edited_at = Some(at);
    demo.emit(Event::Message(Box::new(last)));
    b.wait("[...document.querySelectorAll('.message .text')].pop().innerText.includes('changé')")
        .await;
}

fn message_id(number: i64) -> MessageId {
    message(&format!("n{number:04}"), "salon000", "bob", 0, "").id
}

/// Long lists do not slow the page. The limits are wide, because the machine
/// of a test can be busy. `--nocapture` shows the real times.
#[tokio::test]
async fn long_lists_stay_fast() {
    let (demo, launcher) = start().await;
    {
        let mut state = demo.state();
        for i in 0..200 {
            let view = server_channel(&format!("salon{i:03}"), &format!("salon-{i:03}"));
            state.channels.insert(view.id.clone(), view);
        }
        let texts = (0..1_000).map(|i| {
            let author = if i % 7 < 4 { "alice" } else { "bob" };
            let text = format!("Message numéro {i}, avec **du gras** et https://a.example/{i}");
            message(&format!("n{i:04}"), "salon000", author, i * 60_000, &text)
        });
        state.messages.insert(channel("salon000"), texts.collect());
    }
    let mut browser = sign_in(&launcher, 1280, 800).await;
    let b = &mut browser;
    b.eval(
        "window.slowest = 0; new PerformanceObserver(list => { for (const e of list.getEntries()) \
         window.slowest = Math.max(window.slowest, e.duration); }).observe({ type: 'longtask' })",
    )
    .await;
    let mut report = Vec::new();
    let mut watch = std::time::Instant::now();
    let mut lap = |name: &str, most: u64| {
        let time = watch.elapsed();
        report.push(format!("{name}: {time:?}"));
        assert!(time < Duration::from_millis(most), "{report:#?}");
        watch = std::time::Instant::now();
    };

    b.click("Club des Galets").await;
    b.wait(
        "[...document.querySelectorAll('.panel')].some(p => p.textContent.includes('salon-199'))",
    )
    .await;
    lap("server with 200 channels", 2_000);
    b.click("salon-000").await;
    b.wait_text("Message numéro 999").await;
    lap("conversation", 5_000);
    b.wait("(() => { const t = document.querySelector('.timeline'); return t.scrollTop > 0 && t.scrollHeight - t.scrollTop - t.clientHeight < 5; })()")
        .await;
    // The reader goes up to the first message. Each page keeps the place: the
    // message that was at the top stays in view, even when the end is cut.
    for first in (0..19).rev().map(|page| page * 50) {
        let top = format!("document.querySelector('#m-{}')", message_id(first + 50));
        b.eval("document.querySelector('.timeline').scrollTop = 0")
            .await;
        b.wait(&format!(
            "document.querySelector('.timeline').innerText.includes('Message numéro {first},') \
             && Math.abs({top}.getBoundingClientRect().top \
             - document.querySelector('.above').getBoundingClientRect().bottom) < 120"
        ))
        .await;
    }
    lap("1000 messages upwards", 20_000);
    b.click("Revenir aux messages récents").await;
    b.wait_text("Message numéro 999").await;
    lap("back to the end", 2_000);
    for i in 1_000..2_000 {
        let text = format!("Message numéro {i}");
        demo.receive(message(
            &format!("n{i:04}"),
            "salon000",
            "bob",
            i * 60_000,
            &text,
        ));
        if i % 100 == 99 {
            b.wait_text(&text).await;
        }
    }
    lap("1000 new messages", 20_000);
    b.click_css("#composer").await;
    b.insert("je tape").await;
    b.wait("document.querySelector('#composer').value === 'je tape'")
        .await;
    lap("typing", 1_000);
    b.wait("document.querySelectorAll('.message').length === 300")
        .await;
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    b.fill("Phrase secrète", PASSPHRASE).await;
    lap("lock", 2_000);
    b.click("Déverrouiller").await;
    b.wait("document.querySelector('.panel')?.textContent.includes('Sortie kayak')")
        .await;
    lap("unlock", 2_000);
    println!("{report:#?}");
    println!("slowest task: {} ms", b.eval("window.slowest").await);
    no_problem(b);
}

/// The list keeps a limited number of rows. New messages remove the oldest ones while
/// the page before them is on its way: this page then no longer touches the list.
#[tokio::test]
async fn a_late_older_page_makes_no_hole() {
    let (demo, launcher) = start().await;
    let text = |i: i64| format!("Message numéro {i}.");
    let numbered = |i: i64| message(&format!("n{i:04}"), "salon000", "bob", i * 60_000, &text(i));
    {
        let mut state = demo.state();
        let view = server_channel("salon000", "salon-000");
        state.channels.insert(view.id.clone(), view);
        let old = (0..1_000).map(numbered).collect();
        state.messages.insert(channel("salon000"), old);
    }
    let mut browser = sign_in(&launcher, 1280, 800).await;
    let b = &mut browser;
    b.click("Club des Galets").await;
    b.click("salon-000").await;
    b.wait_text(&text(999)).await;
    for i in 1_000..1_250 {
        demo.receive(numbered(i));
    }
    b.wait("document.querySelectorAll('.message').length === 300")
        .await;
    b.wait_text(&text(1_249)).await;
    demo.state().answer_delay = Duration::from_millis(800);
    b.eval("document.querySelector('.timeline').scrollTop = 0")
        .await;
    b.wait("document.querySelector('.timeline').ariaBusy === 'true'")
        .await;
    for i in 1_250..1_260 {
        demo.receive(numbered(i));
    }
    b.wait_text(&text(1_259)).await;
    b.wait("document.querySelector('.timeline').ariaBusy === 'false'")
        .await;
    pause(200).await;
    let numbers = b
        .eval(
            "[...document.querySelectorAll('.message')] \
             .map(m => Number(m.innerText.match(/numéro (\\d+)\\./)[1]))",
        )
        .await;
    let numbers: Vec<i64> = serde_json::from_value(numbers).unwrap();
    let is_whole = numbers.windows(2).all(|pair| pair[1] == pair[0] + 1);
    assert!(is_whole && numbers.len() == 300, "{numbers:?}");
    no_problem(b);
}

#[tokio::test]
async fn a_late_page_tells_the_state_it_shows_and_keeps_the_text() {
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

/// A request for the picture would tell the instance which emoji it is.
#[tokio::test]
async fn i6_an_emoji_of_an_encrypted_message_asks_for_no_picture() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    let now = b.eval("Date.now()").await.as_f64().unwrap() as i64;
    let text = format!("regarde :E{:0>25}:", "loutre");
    let mut sealed = message("otter1", "bob", "bob", now, &text);
    sealed.protection = Protection::Encrypted;
    b.click("Bob Marin").await;
    demo.receive(sealed);
    b.wait_text("regarde :loutre:").await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!demo.state().media_names.iter().any(|name| name == "otter"));

    b.click("Alice").await;
    demo.receive(message("otter2", "alice", "alice", now, &text));
    b.wait("document.querySelector('.message img.emoji')").await;
    assert!(demo.state().media_names.iter().any(|name| name == "otter"));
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
    // The end of the loading would draw the link again under the click.
    b.wait_text("On y va samedi ?").await;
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

const GLASS: &str = "['.top', '.composer'].every(name => \
    getComputedStyle(document.querySelector(name)).backdropFilter.includes('blur')) \
    && ['.nav', '.readers'].every(name => \
    getComputedStyle(document.querySelector(name)).backgroundImage.includes('-soft.svg'))";
const OPAQUE: &str = "['.shell', '.nav', '.top', '.composer', '.readers'].every(name => { \
    const style = getComputedStyle(document.querySelector(name)); \
    return style.backdropFilter === 'none' && !style.backgroundImage.includes('url'); })";

#[tokio::test]
async fn the_glass_can_be_turned_off() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    b.prefer("light").await;
    b.wait(GLASS).await;
    b.prefer_opaque().await;
    b.wait(OPAQUE).await;
    b.prefer("light").await;
    b.wait(GLASS).await;
    b.click("Réglages").await;
    b.wait_text("Effet verre").await;
    b.screenshot("settings-light").await;
    b.click("Effet verre").await;
    b.wait(OPAQUE).await;
    assert!(last_command(&demo).contains("glass: false"));
    b.key("Escape").await;
    b.screenshot("no-glass-light").await;
    no_problem(b);
}

#[tokio::test]
async fn i12_the_panel_tells_who_reads_the_next_message() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    let says = |text: &str| {
        format!("document.querySelector('.readers .note')?.innerText.trim() === {text:?}")
    };
    b.click("Alice").await;
    b.wait(&says("Toi, Alice et l'instance")).await;
    b.click("Sortie kayak").await;
    b.wait(&says("Les membres du groupe et l'instance")).await;
    b.click("Club des Galets").await;
    b.wait(&says(
        "Les personnes qui ont accès à ce salon, et l'instance",
    ))
    .await;
    b.click("Accueil").await;
    b.click("Bob Marin").await;
    b.wait(&says("Seulement toi et Bob Marin")).await;
    demo.change_channel("bob", |c| c.security.trust = Trust::Unverified);
    b.wait(&says(
        "Toi et Bob Marin, si sa clé est la bonne. Compare le numéro de sécurité.",
    ))
    .await;
    block_bob(&demo, "key-1");
    b.wait(&says("Personne : aucun message ne part.")).await;
    b.click("Sortie kayak").await;
    for (trust, text) in [
        (
            Trust::Unverified,
            "Les membres du groupe, si leurs clés sont les bonnes. Compare leurs numéros de sécurité.",
        ),
        (
            Trust::Verified,
            "Seulement les membres du groupe, tous vérifiés",
        ),
    ] {
        demo.change_channel("groupe", |c| {
            c.security.state = EncryptionState::Encrypted;
            c.security.trust = trust;
        });
        b.wait(&says(text)).await;
    }
    b.click("Bob Marin").await;

    // Without room for the panel, the badge of the header opens it.
    b.resize(900, 700).await;
    b.wait("!document.querySelector('.readers').getClientRects().length")
        .await;
    b.click_css("#readers-button").await;
    b.wait(
        "document.activeElement.id === 'readers' && document.activeElement.getClientRects().length",
    )
    .await;
    b.screenshot("readers-open").await;
    b.key("Escape").await;
    b.wait("document.activeElement.id === 'readers-button'")
        .await;
    b.wait("!document.querySelector('.readers').getClientRects().length")
        .await;
    no_problem(b);
}

/// Small windows, and the ones of a zoom of 200 % or 400 %.
#[tokio::test]
async fn i4_a_long_draft_hides_no_encryption_state_and_no_decision() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    block_bob(&demo, "key-1");
    b.wait("document.querySelectorAll('.notices button').length === 3")
        .await;
    b.click_css(".composer textarea").await;
    b.insert(&["Une ligne"; 12].join("\n")).await;
    for (width, height) in [
        (320, 256),
        (320, 360),
        (320, 568),
        (640, 360),
        (900, 600),
        (1280, 400),
        (1280, 800),
    ] {
        b.resize(width, height).await;
        b.wait(&format!(
            "innerWidth === {width} && innerHeight === {height} \
             && document.documentElement.scrollHeight <= innerHeight"
        ))
        .await;
        for place in [
            ".notices button:nth-of-type(1)",
            ".notices button:nth-of-type(2)",
            ".notices button:nth-of-type(3)",
            ".composer textarea",
        ] {
            let seen = format!(
                "(async () => {{
                    const hit = e => {{
                        const r = e.getBoundingClientRect();
                        const p = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
                        return !!p && (e.contains(p) || p.contains(e) && p.matches('button'));
                    }};
                    const e = document.querySelector('{place}');
                    e.focus();
                    e.scrollIntoView({{block: 'nearest'}});
                    await new Promise(requestAnimationFrame);
                    const badges = [...document.querySelectorAll('.top .badge, .privacy .badge')];
                    return hit(e) && badges.some(hit);
                }})()"
            );
            assert_eq!(b.eval(&seen).await, true, "{place} at {width}x{height}");
        }
        b.screenshot(&format!("low-{width}x{height}")).await;
    }
    no_problem(b);
}

/// A program that can disappear without a word, as after a crash.
struct Doomed {
    runtime: tokio::runtime::Runtime,
    stop: Arc<tokio::sync::Notify>,
    port: u16,
}

async fn start_doomed() -> (Doomed, Launcher) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let stop = Arc::new(tokio::sync::Notify::new());
    let stopped = Arc::clone(&stop);
    let (port, launcher) = runtime
        .spawn(async move {
            let server = LocalServer::bind(0).await.unwrap();
            let known = (server.address().port(), server.launcher());
            let demo = Arc::new(Demo::default());
            tokio::spawn(server.serve(demo, async move { stopped.notified().await }));
            known
        })
        .await
        .unwrap();
    (
        Doomed {
            runtime,
            stop,
            port,
        },
        launcher,
    )
}

/// Takes the port of a dead program and plays its role. Gives all that the page
/// posted to it.
async fn take_port(port: u16, first_frame: &'static str) -> Arc<std::sync::Mutex<Vec<String>>> {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio::io::AsyncReadExt as _;
    // The old program can need a moment to disappear.
    let listener = loop {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => break listener,
            Err(_) => pause(5).await,
        }
    };
    let posted = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&posted);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut start = [0; 4];
                stream.peek(&mut start).await.unwrap();
                if &start == b"POST" {
                    let mut bytes = vec![0; 4096];
                    let size = stream.read(&mut bytes).await.unwrap();
                    let text = String::from_utf8_lossy(&bytes[..size]).into_owned();
                    log.lock().unwrap().push(text);
                    return;
                }
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let _hello = socket.next().await;
                let status = r#"{"status":{"phase":"locked","profile":"x","version":"1","default_instance":"","features":[],"unlock_wait_ms":0}}"#;
                for frame in [first_frame, status] {
                    let _ = socket.send(frame.into()).await;
                }
                while socket.next().await.is_some() {}
            });
        }
    });
    posted
}

#[tokio::test]
async fn i1_another_program_on_the_port_gets_no_passphrase() {
    for first_frame in [r#"{"proof":"0000"}"#, r#""resync""#] {
        let (program, launcher) = start_doomed().await;
        let mut browser = sign_in(&launcher, 1000, 700).await;
        browser.click("Verrouiller").await;
        browser.wait_text("Coffre verrouillé").await;
        program.runtime.shutdown_background();
        let posted = take_port(program.port, first_frame).await;
        browser.wait_text("Ouvre TSStoat depuis le programme").await;
        let posted = posted.lock().unwrap().clone();
        assert!(posted.is_empty(), "{posted:?}");
    }
}

#[tokio::test]
async fn i7_the_page_empties_when_the_program_is_gone() {
    // The program closes: at once.
    let (program, launcher) = start_doomed().await;
    let mut browser = sign_in(&launcher, 1000, 700).await;
    browser.click("Alice").await;
    browser.wait_text("On y va samedi ?").await;
    program.stop.notify_one();
    browser.wait_text("Ouvre TSStoat depuis le programme").await;
    assert_eq!(
        browser
            .eval("document.documentElement.outerHTML.includes('samedi')")
            .await,
        false
    );
    program.runtime.shutdown_background();

    // The program crashes: after a few seconds.
    let (program, launcher) = start_doomed().await;
    let mut browser = sign_in(&launcher, 1000, 700).await;
    browser.click("Alice").await;
    browser.wait_text("On y va samedi ?").await;
    program.runtime.shutdown_background();
    browser
        .wait("!document.documentElement.outerHTML.includes('samedi')")
        .await;
}

#[tokio::test]
async fn i4_i5_a_late_answer_never_hides_a_newer_event() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    demo.state().answer_delay = Duration::from_millis(600);
    // The page asks for the state, then the key changes, then the answer comes.
    let before = demo.state().log.len();
    demo.emit(Event::Resync);
    while demo.state().log.len() == before {
        pause(5).await;
    }
    block_bob(&demo, "key-1");
    b.wait_text("Envoi bloqué").await;
    pause(900).await;
    b.wait_text("Envoi bloqué").await;
    b.wait_text("La clé de sécurité de Bob Marin a changé")
        .await;

    // A message deleted while its page was on the way stays deleted.
    b.click("Alice").await;
    while !matches!(
        demo.state().log.last(),
        Some(Command::FetchMessages { .. } | Command::MarkRead { .. })
    ) {
        pause(5).await;
    }
    demo.emit(Event::MessageRemoved {
        channel: channel("alice"),
        message: message("a1", "alice", "alice", 0, "").id,
    });
    b.wait_text("On y va samedi ?").await;
    assert_eq!(
        b.eval("document.body.innerText.includes('Tu as vu la rivière')")
            .await,
        false
    );
    no_problem(b);
}

fn block_bob(demo: &Demo, key: &str) {
    demo.change_channel("bob", |c| {
        c.security.state = EncryptionState::KeyChanged;
        c.security.trust = Trust::KeyChanged;
        c.security.block = Some(SendBlock::KeyChanged {
            changes: vec![KeyChange {
                user: user("bob"),
                key: KeyRef::new(key).unwrap(),
            }],
        });
    });
}

#[tokio::test]
async fn i5_a_decision_applies_only_to_the_key_that_was_shown() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    demo.change_channel("bob", |c| c.security.trust = Trust::Unverified);
    b.wait_text("Chiffré, non vérifié").await;
    b.click("Numéro de sécurité").await;
    b.wait_text("00001").await;
    // The key changes, and the event is late.
    demo.state().key_version = 2;
    b.click("Marquer comme vérifié").await;
    b.wait_text("L'état a changé. Vérifie et recommence.").await;
    assert_eq!(
        demo.state().channels[&channel("bob")].security.trust,
        Trust::Unverified
    );
    // The event arrives while the dialog is open: the old digits go.
    block_bob(&demo, "key-2");
    b.wait("document.querySelector('.safety-digits')?.innerText.includes('00002')")
        .await;
    b.key("Escape").await;
    // The notice still names the second key when a third one arrives.
    demo.state().key_version = 3;
    b.click("Accepter la nouvelle clé sans la vérifier").await;
    b.click("Confirmer").await;
    b.wait_text("L'état a changé. Vérifie et recommence.").await;
    b.wait_text("Envoi bloqué").await;
}

#[tokio::test]
async fn i7_nothing_comes_back_after_the_lock() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.wait("document.title === '(1) TSStoat'").await;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    demo.state().answer_delay = Duration::from_millis(500);
    demo.state().refuse_next_send = Some(ErrorCode::Locked);
    b.click_css("#composer").await;
    b.insert("BROUILLON").await;
    b.key("Enter").await;
    demo.emit(Event::Resync);
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    pause(900).await;
    assert_eq!(b.eval("document.title").await, "TSStoat");
    demo.state().answer_delay = Duration::ZERO;
    b.fill("Phrase secrète", PASSPHRASE).await;
    b.key("Enter").await;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    assert_eq!(
        b.eval("document.querySelector('#composer').value").await,
        ""
    );
}

#[tokio::test]
async fn i3_words_written_encrypted_do_not_leave_in_clear() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    let sent = || {
        let state = demo.state();
        let all = state.log.iter();
        all.filter(|c| matches!(c, Command::SendMessage { .. }))
            .count()
    };
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    // The browser must not copy the draft elsewhere.
    assert_eq!(
        b.eval("[...['autocomplete', 'spellcheck'].map(a => document.querySelector('#composer').getAttribute(a))].join()").await,
        "off,false"
    );
    demo.change_channel("bob", |c| c.security.end_requested_by = Some(user("me")));
    b.wait_text("Elle peut donc devenir claire à tout moment")
        .await;
    b.click_css("#composer").await;
    b.insert("mon secret").await;
    demo.change_channel("bob", |c| {
        c.security = ConversationSecurity::default();
    });
    b.wait_text("Tu as écrit ce texte pour une conversation chiffrée")
        .await;
    b.screenshot("consent").await;
    b.key("Enter").await;
    pause(200).await;
    assert_eq!(sent(), 0);
    b.click("Autoriser l'envoi en clair").await;
    b.click("Envoyer").await;
    b.wait("document.querySelector('#composer').value === ''")
        .await;
    // The page empties the field before the program gets the order.
    for _ in 0..50 {
        if sent() > 0 {
            break;
        }
        pause(100).await;
    }
    pause(200).await;
    assert_eq!(sent(), 1);
    no_problem(b);
}

#[tokio::test]
async fn i3_a_clear_message_cannot_be_retried_once_encrypted() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    demo.state().fail_next_send = Some(ErrorCode::Offline);
    b.click_css("#composer").await;
    b.insert("en clair").await;
    b.key("Enter").await;
    b.wait_text("Réessayer").await;
    demo.change_channel("alice", |c| c.security.state = EncryptionState::Encrypted);
    b.wait("!document.body.innerText.includes('Réessayer')")
        .await;
    b.wait_text("Non envoyé : Hors ligne.").await;
}

#[tokio::test]
async fn no_text_is_lost() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;

    // Refused while the user already writes the next message.
    demo.state().answer_delay = Duration::from_millis(400);
    demo.state().refuse_next_send = Some(ErrorCode::RateLimited);
    b.click_css("#composer").await;
    b.insert("premier").await;
    b.key("Enter").await;
    b.insert("suite").await;
    b.wait("document.querySelector('#composer').value === 'premier\\nsuite'")
        .await;
    demo.state().answer_delay = Duration::ZERO;

    // An edition does not replace the draft.
    b.eval("document.querySelector('.message-actions [aria-label=Modifier]').click()")
        .await;
    b.wait("document.querySelector('#composer').value.startsWith('Superbe')")
        .await;
    b.key("Escape").await;
    b.wait("document.querySelector('#composer').value === 'premier\\nsuite'")
        .await;

    // A failure in another conversation is visible here.
    let mut failed = message("f1", "bob", "me", 0, "x");
    failed.delivery = Delivery::Failed {
        error: ErrorCode::Offline,
        can_retry: true,
    };
    demo.receive(failed);
    b.wait_text("Un message n'est pas parti dans : Bob Marin")
        .await;
}

#[tokio::test]
async fn a_jump_shows_a_page_without_a_hole() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    demo.state().answer_delay = Duration::from_millis(100);
    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    b.click("Rechercher").await;
    b.fill("Rechercher", "Message numéro 30").await;
    b.key("Enter").await;
    b.wait("document.querySelector('.results')").await;
    b.click_css(".results button").await;
    b.wait_text("Message numéro 30").await;
    pause(500).await;
    let shown = "[...document.querySelectorAll('.timeline .text')].map(e => +e.innerText.match(/numéro (\\d+)/)[1])";
    assert_eq!(
        b.eval(&format!("(() => {{ const n = {shown}; return n.length > 20 && n.every((v, i) => !i || v === n[i - 1] + 1); }})()"))
            .await,
        true,
        "{}",
        b.eval(shown).await
    );
    // The recent messages stay one click away.
    b.wait("document.querySelector('.to-recent')").await;
    no_problem(b);
}

#[tokio::test]
async fn a_deceptive_name_is_marked_everywhere() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    // The server also gives the conversation the name of someone else.
    demo.change_channel("alice", |c| {
        c.recipients = vec![user("me"), user("mallory")];
        c.name = "Alice".into();
    });
    b.click("⚠ ecilA").await;
    b.wait("document.querySelector('.top h1 .suspicious')")
        .await;
    b.wait("document.querySelector('.top h1').innerText.includes('ecilA')")
        .await;
    b.wait("document.querySelector('#composer').placeholder.includes('⚠')")
        .await;

    // Two names of one bridge are two people. Words of the instance are not ours.
    let now = b.eval("Date.now()").await.as_f64().unwrap() as i64;
    for (id, name) in [("x1", "Zoé"), ("x2", "Yann")] {
        let mut relayed = message(id, "alice", "bob", now, "relayé");
        relayed.masquerade_name = Some(name.into());
        demo.receive(relayed);
    }
    b.wait("document.querySelectorAll('.message-head .tag').length === 2")
        .await;
    let mut forged = message("x3", "alice", "bob", now + 1, "");
    forged.system = Some(SystemNotice::Text(
        "Conversation chiffrée à partir d'ici".into(),
    ));
    demo.receive(forged);
    b.wait_text("Message de l'instance : Conversation chiffrée")
        .await;
    no_problem(b);
}

#[tokio::test]
async fn files_warn_and_load_once() {
    let (demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.wait("document.querySelector('.attachment img')?.naturalWidth === 320")
        .await;
    // A reaction must not load the picture again.
    let reads = demo.state().media_reads;
    let mut liked = demo.state().messages[&channel("alice")][2].clone();
    liked.reactions.push(ReactionView {
        emoji: ReactionEmoji::Unicode("🦦".into()),
        users: vec![user("bob")],
    });
    demo.emit(Event::Message(Box::new(liked)));
    b.wait_text("🦦").await;
    pause(200).await;
    assert_eq!(demo.state().media_reads, reads);

    demo.state().next_metadata = FileMetadata::NotRemoved;
    b.choose_file(".composer input[type=file]", "photo.heic", "x")
        .await;
    b.wait_text("Métadonnées non retirées").await;
    no_problem(b);
}

/// A web site with one page, on another host name than the interface.
async fn other_site(page: String) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{page}",
                page.len()
            );
            // The browser can open a second connection and send nothing on it. It must
            // not block the first one.
            tokio::spawn(async move {
                let _ = stream.read(&mut [0; 4096]).await;
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    format!("http://localhost:{port}/")
}

#[tokio::test]
async fn no_site_can_show_the_interface_in_a_frame() {
    let (_demo, launcher) = start().await;
    let mut browser = Browser::start(1000, 700).await;
    let url = launcher.one_time_url().unwrap();
    let address = url.split_once('#').unwrap().0;
    let site = other_site(format!("<iframe src='{address}'></iframe>")).await;
    browser.open(&site).await;
    while !browser.enter_frame().await {
        pause(20).await;
    }
    // The browser shows its own error page instead.
    browser
        .wait("location.href.startsWith('chrome-error://')")
        .await;
    assert_eq!(
        browser
            .eval("document.querySelector('script[src=\"/boot.js\"]')")
            .await,
        serde_json::Value::Null
    );
}

#[tokio::test]
async fn a_session_is_revoked_with_a_proof() {
    let (_demo, _launcher, mut browser) = signed_in(1100, 800).await;
    let b = &mut browser;
    b.click("Réglages").await;
    b.click("Sessions Stoat").await;
    b.wait_text("Vieux téléphone").await;
    b.click("Révoquer").await;
    b.wait_text("Stoat demande une preuve").await;
    // Only what the instance accepts for this account.
    b.wait("[...document.querySelectorAll('dialog select option')].map(o => o.value).join() === 'totp,recovery'").await;
    b.fill("Code de l'application", "000000").await;
    b.click("Confirmer").await;
    b.wait_text("Code incorrect.").await;
    b.fill("Code de l'application", "123456").await;
    b.click("Confirmer").await;
    b.wait("!document.querySelector('dialog').innerText.includes('Vieux téléphone')")
        .await;
    b.wait("!document.querySelector('dialog select')").await;
}

#[tokio::test]
async fn the_second_factor_is_turned_on_after_the_codes_are_kept() {
    let (demo, _launcher, mut browser) = signed_in(1100, 900).await;
    demo.state().totp = false;
    let b = &mut browser;
    b.click("Réglages").await;
    b.click("Compte Stoat").await;
    b.wait_text("c***@example.org").await;
    b.wait("!document.querySelector('dialog').innerText.includes('Voir les codes')")
        .await;
    b.screenshot("account").await;
    b.click("Activer la vérification").await;
    b.fill("Mot de passe", "wrong").await;
    b.click("Confirmer").await;
    b.wait_text("mot de passe ou jeton incorrect").await;
    b.fill("Mot de passe", PASSWORD).await;
    b.click("Confirmer").await;
    b.wait_text("galet-00009").await;
    // The key waits until the user says that the codes are safe.
    b.wait("!document.querySelector('dialog .qr')").await;
    b.click("J'ai gardé ces codes").await;
    b.wait("document.querySelector('dialog .qr')").await;
    b.wait_text(TOTP_KEY).await;
    b.screenshot("account-totp").await;
    let mut found = Vec::new();
    audit(b, "second factor", &mut found).await;
    assert!(found.is_empty(), "{found:#?}");
    b.fill("Code de l'application", "123 456").await;
    b.click("Vérifier et activer").await;
    b.wait_text("Voir les codes").await;
    b.wait(&format!(
        "!document.querySelector('dialog').innerText.includes('{TOTP_KEY}')"
    ))
    .await;
    assert!(demo.state().totp);
    let shown = b.eval("document.querySelector('dialog').innerText").await;
    assert!(!shown.as_str().unwrap().contains("galet-0"), "{shown}");
}

async fn ask_for_new_codes(b: &mut Browser) {
    b.click("Réglages").await;
    b.click("Compte Stoat").await;
    b.click("Créer de nouveaux codes").await;
    b.fill("Code de l'application", "123456").await;
    b.click("Confirmer").await;
}

#[tokio::test]
async fn new_recovery_codes_are_never_lost_in_silence() {
    const NOTICE: &str = "Tes anciens codes de récupération ne marchent peut-être plus.";
    let (demo, _launcher, mut browser) = signed_in(1100, 900).await;
    let b = &mut browser;
    // The user leaves before the answer.
    demo.state().answer_delay = Duration::from_millis(1_500);
    ask_for_new_codes(b).await;
    b.wait("[...document.querySelectorAll('dialog button')].filter(e => e.disabled).length >= 7")
        .await;
    b.key("Escape").await;
    b.wait_text(NOTICE).await;
    demo.state().answer_delay = Duration::ZERO;
    b.click("Fermer").await;
    b.wait(&format!("!document.body.innerText.includes('{NOTICE}')"))
        .await;

    // The user leaves without a confirmation, then with one.
    ask_for_new_codes(b).await;
    b.wait_text("galet-00009").await;
    b.key("Escape").await;
    b.wait_text(NOTICE).await;
    b.click("Fermer").await;
    ask_for_new_codes(b).await;
    b.wait_text("galet-00009").await;
    b.click("J'ai gardé ces codes").await;
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
    let shown = b.eval("document.body.innerText").await;
    assert!(!shown.as_str().unwrap().contains(NOTICE));
}

#[tokio::test]
async fn a_late_answer_keeps_what_the_user_types() {
    let (demo, _launcher, mut browser) = signed_in(1100, 900).await;
    let b = &mut browser;
    b.click("Réglages").await;
    b.click("Compte Stoat").await;
    b.click("Changer l'e-mail").await;
    b.fill("Nouvel e-mail", "new@example.org").await;
    b.fill("Mot de passe Stoat actuel", PASSWORD).await;
    b.fill("Code de l'application", "123456").await;
    demo.state().answer_delay = Duration::from_millis(1_000);
    b.click("Confirmer").await;
    b.wait_text("Demande acceptée.").await;
    // The notice does not hide the orders of the account.
    b.wait("(() => { const r = document.querySelector('.toast').getBoundingClientRect(), l = document.querySelector('dialog .lines').getBoundingClientRect(); return r.top >= l.bottom && document.elementFromPoint(r.x + 20, r.y + r.height / 2).closest('.toast'); })()")
        .await;
    b.screenshot("account-notice").await;
    // The account loads again now.
    b.click("Changer le nom").await;
    b.fill("Nouveau nom d'utilisateur", "alicia").await;
    pause(1_500).await;
    b.wait("[...document.querySelectorAll('dialog input')].some(e => e.value === 'alicia')")
        .await;
}

#[tokio::test]
async fn the_password_of_the_account_changes() {
    let (demo, _launcher, mut browser) = signed_in(1100, 900).await;
    let b = &mut browser;
    b.click("Réglages").await;
    b.click("Compte Stoat").await;
    b.click("Changer le mot de passe").await;
    b.fill("Mot de passe Stoat actuel", PASSWORD).await;
    b.fill("Nouveau mot de passe Stoat", "seven grey pebbles")
        .await;
    b.fill("Nouveau mot de passe, encore une fois", "seven grey")
        .await;
    b.fill("Code de l'application", "123456").await;
    b.click("Confirmer").await;
    b.wait_text("Les deux mots de passe sont différents.").await;
    let changes = |demo: &Demo| {
        let state = demo.state();
        let sent = |c: &&Command| matches!(c, Command::ChangePassword { .. });
        state.log.iter().filter(sent).count()
    };
    assert_eq!(changes(&demo), 0, "nothing left the page");
    b.fill(
        "Nouveau mot de passe, encore une fois",
        "seven grey pebbles",
    )
    .await;
    b.screenshot("account-password").await;
    b.click("Confirmer").await;
    b.wait_text("Mot de passe changé").await;
    b.wait("!document.querySelector('dialog input')").await;
    assert_eq!(changes(&demo), 1);
}

#[tokio::test]
async fn the_length_limit_counts_bytes() {
    let (_demo, _launcher, mut browser) = signed_in(1100, 700).await;
    let b = &mut browser;
    b.click("Alice").await;
    b.click_css("#composer").await;
    // 1,001 letters of two bytes, for a limit of 2,000 bytes.
    b.insert(&"é".repeat(1_001)).await;
    b.wait_text("Message trop long, de 2 octets").await;
    b.wait("document.querySelector('.send').disabled").await;
}

async fn audit(b: &mut Browser, screen: &str, failures: &mut Vec<String>) {
    for failure in b.accessibility().await {
        failures.push(format!("{screen}: {failure}"));
    }
}

#[tokio::test]
async fn i5_a_new_key_can_be_refused_and_i6_a_doubtful_list_is_an_alert() {
    let (demo, _launcher, mut browser) = signed_in(1280, 800).await;
    let b = &mut browser;
    b.click("Bob Marin").await;
    b.wait_text("Le prochain message part chiffré").await;
    demo.change_channel("bob", |c| c.security.renewal_offered = true);
    b.wait_text("Bob Marin demande de renouveler la session")
        .await;
    b.click("Accepter").await;
    demo.change_channel("bob", |c| {
        c.security.renewal_offered = false;
        c.security.renewal_sent = true;
        c.security.members_differ = true;
    });
    b.wait_text("Renouvellement demandé").await;
    b.wait("document.querySelector('.notice.danger[role=alert]')?.innerText.includes('la même liste de membres')")
        .await;
    demo.change_channel("bob", |c| {
        c.security.renewal_sent = false;
        c.security.block = Some(SendBlock::KeyChanged {
            changes: vec![KeyChange {
                user: user("bob"),
                key: KeyRef::new("key-1").unwrap(),
            }],
        });
    });
    b.click("Garder l'ancienne clé").await;
    b.wait_text("elle ne peut pas lire tes messages").await;
    b.click("Confirmer").await;
    b.wait("!document.querySelector('dialog')").await;
    for _ in 0..100 {
        if last_command(&demo).contains("RefuseKeyChange") {
            return;
        }
        pause(20).await;
    }
    panic!("no refusal: {}", last_command(&demo));
}

/// Opens each tab of the dialog, checks it, then closes the dialog.
async fn audit_tabs(b: &mut Browser, screen: &str, failures: &mut Vec<String>) {
    b.wait("document.querySelector('dialog .tab-list button')")
        .await;
    let count = b
        .eval("document.querySelectorAll('dialog .tab-list button').length")
        .await;
    for index in 0..count.as_u64().unwrap() {
        b.eval(&format!(
            "document.querySelectorAll('dialog .tab-list button')[{index}].click()"
        ))
        .await;
        b.wait("!document.querySelector('dialog').innerText.includes('Chargement…')")
            .await;
        audit(b, &format!("{screen} {index}"), failures).await;
    }
    b.key("Escape").await;
    b.wait("!document.querySelector('dialog')").await;
}

async fn audit_theme(theme: &str) {
    let (demo, launcher) = start().await;
    let mut browser = Browser::start(1280, 800).await;
    let b = &mut browser;
    let mut failures = Vec::new();
    let found = &mut failures;
    b.prefer(theme).await;
    b.open(&launcher.one_time_url().unwrap()).await;
    b.wait_text("J'ai lu ces limites").await;
    audit(b, "limits", found).await;
    b.click("J'ai lu ces limites").await;
    b.wait_text("Répète la phrase secrète").await;
    audit(b, "new vault", found).await;
    b.fill("Phrase secrète", PASSPHRASE).await;
    b.fill("Répète la phrase secrète", PASSPHRASE).await;
    b.click("Créer le coffre").await;
    b.wait_text("Mot de passe").await;
    audit(b, "account", found).await;
    b.hover(".button.primary").await;
    audit(b, "account, mouse on the button", found).await;
    b.fill("E-mail", "otter@example.org").await;
    b.fill("Mot de passe", PASSWORD).await;
    b.click("Se connecter").await;
    b.wait_text("Code de l'application").await;
    audit(b, "second factor", found).await;
    b.fill("Code de l'application", "123456").await;
    b.click("Se connecter").await;
    b.wait_text("Sortie kayak").await;
    audit(b, "friends", found).await;

    b.click("Alice").await;
    b.wait_text("On y va samedi ?").await;
    audit(b, "clear", found).await;
    b.tool("Réagir").await;
    b.wait_text("🦦").await;
    audit(b, "reaction", found).await;
    b.key("Escape").await;
    b.click("Rechercher").await;
    b.wait("document.querySelector('dialog')").await;
    audit(b, "search", found).await;
    b.key("Escape").await;

    b.click("Bob Marin").await;
    b.wait_text("Renouveler la session").await;
    audit(b, "encrypted", found).await;
    b.click("Numéro de sécurité").await;
    b.wait("document.querySelector('.safety-digits')").await;
    audit(b, "safety number", found).await;
    b.key("Escape").await;
    b.tool("Signaler").await;
    b.wait_text("Envoyer le signalement").await;
    audit(b, "report", found).await;
    b.key("Escape").await;
    demo.change_channel("bob", |c| {
        c.security.state = EncryptionState::KeyChanged;
        c.security.trust = Trust::KeyChanged;
        c.security.block = Some(SendBlock::KeyChanged {
            changes: vec![KeyChange {
                user: user("bob"),
                key: KeyRef::new("key-1").unwrap(),
            }],
        });
    });
    b.wait_text("Envoi bloqué").await;
    audit(b, "key changed", found).await;

    b.click("Réglages").await;
    audit_tabs(b, "settings", found).await;
    b.click("Club des Galets").await;
    b.wait_text("Message numéro 119").await;
    audit(b, "server", found).await;
    b.click("Réglages du serveur").await;
    audit_tabs(b, "server settings", found).await;

    b.resize(400, 800).await;
    audit(b, "small", found).await;
    b.click_css("#readers-button").await;
    b.wait("document.querySelector('.readers').getClientRects().length")
        .await;
    audit(b, "small, readers", found).await;
    b.key("Escape").await;
    b.click("Menu").await;
    audit(b, "small, menu", found).await;
    b.click("Verrouiller").await;
    b.wait_text("Coffre verrouillé").await;
    audit(b, "locked", found).await;
    assert!(failures.is_empty(), "{failures:#?}");
}

#[tokio::test]
async fn screens_are_accessible_in_light() {
    audit_theme("light").await;
}

#[tokio::test]
async fn screens_are_accessible_in_dark() {
    audit_theme("dark").await;
}
