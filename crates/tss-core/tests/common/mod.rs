//! Helpers of the tests that run the whole program against the simulated server.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod person;

use std::path::Path;
use std::time::Duration;

use tokio::sync::broadcast::Receiver;
use tss_core::program::Program;
use tss_core::session::Config;
use tss_ipc::{Command, Connection, ErrorCode, Event, Phase, Reply, SecretInput};
use tss_mock::{MockServer, TestUser};
use tss_stoat::ClientConfig;
use tss_stoat::gateway::GatewayConfig;
use tss_store::Profile;

pub const PASSPHRASE: &str = "velours-cactus-orbite-lundi";

pub fn secret(text: &str) -> SecretInput {
    SecretInput::from(text.to_owned())
}

pub fn program(base: &Path) -> Program {
    let config = Config {
        profile_name: "test".into(),
        default_instance: String::new(),
        version: "0".into(),
        features: Vec::new(),
        client: ClientConfig {
            request_timeout: Duration::from_secs(2),
            ..ClientConfig::default()
        },
        gateway: GatewayConfig {
            min_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(80),
            ..GatewayConfig::default()
        },
    };
    Program::new(Profile::open(base, "test").unwrap(), config)
}

pub async fn run(program: &Program, command: Command) -> Result<Reply, ErrorCode> {
    program.dispatch(command).await.map_err(|error| error.code)
}

pub async fn create(program: &Program) {
    let passphrase = secret(PASSPHRASE);
    run(program, Command::CreateVault { passphrase })
        .await
        .unwrap();
}

pub async fn unlock(program: &Program) {
    let passphrase = secret(PASSPHRASE);
    run(program, Command::Unlock { passphrase }).await.unwrap();
}

pub fn login(mock: &MockServer, user: &TestUser) -> Command {
    Command::Login {
        instance: mock.url(),
        email: user.email.clone(),
        password: secret(&user.password),
    }
}

pub fn phase(program: &Program) -> Phase {
    program.sessions().status().unwrap().phase
}

pub async fn until(events: &mut Receiver<Event>, wanted: impl Fn(&Event) -> bool) {
    let wait = async { while !wanted(&events.recv().await.unwrap()) {} };
    // Windows takes about 2 seconds to refuse each connection to a closed local port.
    tokio::time::timeout(Duration::from_secs(30), wait)
        .await
        .expect("the event did not arrive");
}

pub fn online(event: &Event) -> bool {
    matches!(event, Event::Connection(Connection::Online))
}

pub fn is_phase(event: &Event, phase: Phase) -> bool {
    matches!(event, Event::Status(status) if status.phase == phase)
}
