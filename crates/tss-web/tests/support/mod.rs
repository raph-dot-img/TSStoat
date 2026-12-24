pub mod browser;
pub mod demo;

use browser::Browser;
use demo::{Demo, PASSPHRASE, PASSWORD};
use std::sync::Arc;
use tss_web::{Launcher, LocalServer};

pub async fn start() -> (Arc<Demo>, Launcher) {
    let server = LocalServer::bind(0).await.unwrap();
    let launcher = server.launcher();
    let demo = Arc::new(Demo::default());
    tokio::spawn(server.serve(Arc::clone(&demo), std::future::pending()));
    (demo, launcher)
}

pub async fn sign_in(launcher: &Launcher, width: u32, height: u32) -> Browser {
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

pub fn no_problem(browser: &Browser) {
    assert!(browser.problems.is_empty(), "{:#?}", browser.problems);
}
