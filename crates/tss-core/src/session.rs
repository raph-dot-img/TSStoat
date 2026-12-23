//! Life of the vault and of the Stoat session: create, unlock, sign in,
//! connect, sign out, lock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tokio::task::{JoinHandle, JoinSet};
use tss_ipc::{
    ApiError, AppStatus, Command, Connection, ErrorCode, Event, Feature, LoginOutcome, MfaMethod,
    MfaTicketRef, PassphraseStrength, Phase, Proxy, Reply, SecretInput, Settings,
};
use tss_stoat::gateway::{GatewayConfig, GatewayEvent, StopReason};
use tss_stoat::state::StoatState;
use tss_stoat::{ApiUrl, Client, ClientConfig, Connector, Credentials, HumanAction, Id};
use tss_store::passphrase::{self, WordList};
use tss_store::{Batch, Database, Profile, Space};
use zeroize::Zeroizing;

use crate::error::{outbox_error, store_error};
use crate::live::{Link, Live};
use crate::outbox::{SharedDatabase, with_database};
use crate::uploads::Uploads;
use crate::views::error as api_error;

pub(crate) const SPACE: Space = Space::new("program");
/// The settings, in the format of 0.1.0. That version refuses an unknown field,
/// and then does not open the vault. A newer setting goes in its own record.
pub(crate) const SETTINGS: &[u8] = b"settings";
const GLASS: &[u8] = b"settings-glass";
/// Not in the settings: see [`Proxy`].
const PROXY: &[u8] = b"proxy";
const ACCOUNT: &[u8] = b"account";
/// Account that this profile belongs to. It stays after a sign-out, because the
/// history and the keys of the profile are those of this account.
pub(crate) const OWNER: &[u8] = b"owner";
/// Name in the list of sessions of the Stoat account.
const SESSION_NAME: &str = "TSStoat";
const MAX_TICKETS: usize = 8;
const MAX_AUTO_LOCK_MINUTES: u32 = 24 * 60;
const LOCK_CHECK: Duration = Duration::from_secs(5);
const EVENT_QUEUE: usize = 1024;

type Result<T> = std::result::Result<T, ApiError>;

/// What the program gives at the start.
#[derive(Clone, Debug)]
pub struct Config {
    pub profile_name: String,
    /// Address that the sign-in form proposes.
    pub default_instance: String,
    pub version: String,
    pub features: Vec<Feature>,
    pub client: ClientConfig,
    pub gateway: GatewayConfig,
}

/// The program behind the interface.
pub struct Sessions {
    config: Config,
    profile: Profile,
    events: broadcast::Sender<Event>,
    vault: Mutex<Option<Arc<Open>>>,
    /// Commands that change the phase run one at a time.
    phase_change: tokio::sync::Mutex<()>,
}

/// Everything that exists only while the vault is open.
pub struct Open {
    pub(crate) database: SharedDatabase,
    pub(crate) settings: Mutex<Settings>,
    route: Mutex<Route>,
    uploads: Mutex<Uploads>,
    /// One change of the Stoat account at a time.
    pub(crate) account_orders: tokio::sync::Mutex<()>,
    /// Work for the signed-in account. It stops with the session.
    tasks: Mutex<JoinSet<()>>,
    activity: Mutex<Activity>,
    tickets: Mutex<HashMap<MfaTicketRef, PendingLogin>>,
    online: Mutex<Option<Online>>,
    lock_timer: Mutex<Option<JoinHandle<()>>>,
}

/// The proxy that the user chose, and the network settings that apply it.
#[derive(Clone)]
struct Route {
    proxy: Proxy,
    client: ClientConfig,
}

impl Route {
    /// An address that cannot be used is an error, never a direct connection.
    fn new(proxy: Proxy, base: &ClientConfig) -> Result<Self> {
        let route = match &proxy {
            Proxy::Direct => Ok(None),
            Proxy::Tor { address } => tss_stoat::Proxy::tor(address).map(Some),
            Proxy::Socks5 { address } => tss_stoat::Proxy::socks5(address).map(Some),
        };
        Ok(Self {
            proxy,
            client: ClientConfig {
                proxy: route.map_err(|_| ErrorCode::BadRequest)?,
                ..base.clone()
            },
        })
    }
}

struct PendingLogin {
    connector: Connector,
    ticket: SecretString,
}

/// A stored account, and its connection.
struct Online {
    link: Arc<Mutex<Link>>,
    task: JoinHandle<()>,
}

#[derive(Clone, Copy)]
struct Activity {
    /// Does not count the sleep of the machine on every system.
    steady: Instant,
    /// Counts the sleep, but the user can change it.
    wall: SystemTime,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Owner {
    pub instance: String,
    pub user: Id,
}

#[derive(Serialize, Deserialize)]
struct Account {
    owner: Owner,
    token: Zeroizing<String>,
    /// Name of the session on the instance. Unknown for a pasted token.
    session: Option<Id>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn secret(input: &SecretInput) -> SecretString {
    SecretString::from(input.expose())
}

fn internal<E>(_: E) -> ApiError {
    ErrorCode::Internal.into()
}

/// The settings can come from the page or from a backup.
pub(crate) fn are_permitted(settings: &Settings) -> bool {
    (1..=MAX_AUTO_LOCK_MINUTES).contains(&settings.auto_lock_minutes)
}

/// Name of the instance in the keys of the account: its host.
pub(crate) fn host_of(instance: &str) -> String {
    ApiUrl::parse(instance)
        .map(|url| url.authority().to_owned())
        .unwrap_or_default()
}

impl Activity {
    fn now() -> Self {
        Self {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    fn idle(&self) -> Duration {
        let wall = self.wall.elapsed().unwrap_or_default();
        self.steady.elapsed().max(wall)
    }
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(
    database: &Database,
    key: &[u8],
) -> std::result::Result<Option<T>, crate::outbox::OutboxError> {
    database
        .get(SPACE, key)?
        .map(|value| serde_json::from_slice(&value))
        .transpose()
        .map_err(|_| crate::outbox::OutboxError::Damaged)
}

pub(crate) fn read_settings(
    database: &Database,
) -> std::result::Result<Option<Settings>, crate::outbox::OutboxError> {
    let settings: Option<Settings> = read(database, SETTINGS)?;
    let glass: Option<bool> = read(database, GLASS)?;
    Ok(settings.map(|found| Settings {
        glass: glass.unwrap_or(found.glass),
        ..found
    }))
}

fn in_first_format(settings: &Settings) -> serde_json::Result<serde_json::Value> {
    let mut old = serde_json::to_value(settings)?;
    if let Some(fields) = old.as_object_mut() {
        fields.remove("glass");
    }
    Ok(old)
}

pub(crate) fn put_settings(batch: &mut Batch, settings: &Settings) -> serde_json::Result<()> {
    batch.put(
        SPACE,
        SETTINGS,
        &serde_json::to_vec(&in_first_format(settings)?)?,
    );
    batch.put(SPACE, GLASS, &serde_json::to_vec(&settings.glass)?);
    Ok(())
}

fn put<T: Serialize>(batch: &mut Batch, key: &[u8], value: &T) -> Result<()> {
    let value = Zeroizing::new(serde_json::to_vec(value).map_err(internal)?);
    batch.put(SPACE, key, &value);
    Ok(())
}

impl Open {
    pub(crate) fn uploads(&self) -> MutexGuard<'_, Uploads> {
        lock(&self.uploads)
    }

    pub(crate) fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = lock(&self.tasks);
        // Forgets the ones that are finished.
        while tasks.try_join_next().is_some() {}
        tasks.spawn(task);
    }

    pub(crate) async fn commit(&self, batch: Batch) -> Result<()> {
        with_database(&self.database, move |database| Ok(database.commit(&batch)?))
            .await
            .map_err(|error| outbox_error(&error))
    }

    async fn read<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        key: &'static [u8],
    ) -> Result<Option<T>> {
        with_database(&self.database, move |database| read(database, key))
            .await
            .map_err(|error| outbox_error(&error))
    }

    /// Closes everything. The keys are gone when this returns.
    fn close(&self) {
        if let Some(timer) = lock(&self.lock_timer).take() {
            timer.abort();
        }
        self.disconnect();
        self.forget_tickets();
        self.database.close();
    }

    /// Ends the sign-ins that wait for a code, with their connections.
    fn forget_tickets(&self) {
        for (_, login) in lock(&self.tickets).drain() {
            login.connector.close();
        }
    }

    fn disconnect(&self) {
        if let Some(online) = lock(&self.online).take() {
            online.task.abort();
            // A call can outlive the page and the vault. It must not keep the old route.
            if let Some(client) = &lock(&online.link).client {
                client.close();
            }
            // A task that is still running finds nothing to use, and nothing
            // more goes to the page.
            lock(&online.link).close();
            lock(&self.tasks).abort_all();
        }
        self.uploads().clear();
    }
}

impl Sessions {
    #[must_use]
    pub fn new(profile: Profile, config: Config) -> Arc<Self> {
        Arc::new(Self {
            config,
            profile,
            events: broadcast::channel(EVENT_QUEUE).0,
            vault: Mutex::new(None),
            phase_change: tokio::sync::Mutex::new(()),
        })
    }

    #[must_use]
    pub fn is_unlocked(&self) -> bool {
        lock(&self.vault).is_some()
    }

    /// Events from now on. The caller sends [`Sessions::status`] first.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, event: Event) {
        // No receiver means that no page is open.
        let _ = self.events.send(event);
    }

    pub(crate) fn open(&self) -> Result<Arc<Open>> {
        lock(&self.vault)
            .clone()
            .ok_or_else(|| ErrorCode::Locked.into())
    }

    /// The connected client.
    pub fn client(&self) -> Result<Client> {
        let open = self.open()?;
        let online = lock(&open.online);
        let online = online.as_ref().ok_or(ErrorCode::NotLoggedIn)?;
        let client = lock(&online.link).client.clone();
        client.ok_or_else(|| ErrorCode::Offline.into())
    }

    /// Reads the state that the events of Stoat built.
    pub fn with_state<T>(&self, job: impl FnOnce(&StoatState, Connection) -> T) -> Result<T> {
        let open = self.open()?;
        let online = lock(&open.online);
        let online = online.as_ref().ok_or(ErrorCode::NotLoggedIn)?;
        let link = lock(&online.link);
        Ok(job(&link.state, link.connection))
    }

    /// The signed-in account.
    pub(crate) fn live(self: &Arc<Self>) -> Result<Live> {
        let open = self.open()?;
        let online = lock(&open.online);
        let link = Arc::clone(&online.as_ref().ok_or(ErrorCode::NotLoggedIn)?.link);
        drop(online);
        Ok(Live {
            sessions: Arc::clone(self),
            open,
            link,
        })
    }

    pub fn status(&self) -> Result<AppStatus> {
        let phase = match &*lock(&self.vault) {
            Some(open) if lock(&open.online).is_some() => Phase::Ready,
            Some(_) => Phase::LoggedOut,
            None if self.profile.has_vault().map_err(|e| store_error(&e))? => Phase::Locked,
            None => Phase::NoVault,
        };
        Ok(AppStatus {
            phase,
            profile: self.config.profile_name.clone(),
            version: self.config.version.clone(),
            default_instance: self.config.default_instance.clone(),
            features: self.config.features.iter().copied().collect(),
            // The local server knows this value and sets it.
            unlock_wait_ms: 0,
        })
    }

    fn emit_status(&self) {
        if let Ok(status) = self.status() {
            self.emit(Event::Status(status));
        }
    }

    /// Runs a command about the vault or the session. `Ok(Err(command))` gives
    /// back a command that belongs to another part of the program.
    pub async fn dispatch(
        self: &Arc<Self>,
        command: Command,
    ) -> Result<std::result::Result<Reply, Command>> {
        let reply = match command {
            Command::Status => Reply::Status(self.status()?),
            Command::CreateVault { passphrase } => {
                self.open_vault(passphrase, |profile, phrase| profile.create(phrase))
                    .await?
            }
            Command::Unlock { passphrase } => {
                self.open_vault(passphrase, |profile, phrase| profile.unlock(phrase))
                    .await?
            }
            Command::Lock => {
                let _guard = self.phase_change.lock().await;
                self.lock_now().await?;
                Reply::Done
            }
            Command::Activity => {
                *lock(&self.open()?.activity) = Activity::now();
                Reply::Done
            }
            Command::GeneratePassphrase => {
                let list = match self.open() {
                    Ok(open) if lock(&open.settings).locale == tss_ipc::Locale::En => {
                        WordList::English
                    }
                    _ => WordList::French,
                };
                let phrase = passphrase::generate(list).map_err(|e| store_error(&e))?;
                Reply::Passphrase(SecretInput::from(phrase.expose_secret().to_owned()))
            }
            Command::EstimatePassphrase { passphrase } => {
                let strength = blocking(move || passphrase::estimate(&secret(&passphrase))).await?;
                Reply::Strength(PassphraseStrength {
                    bits: strength.bits,
                    acceptable: strength.is_accepted(),
                })
            }
            Command::ChangePassphrase { current, new } => {
                let _guard = self.phase_change.lock().await;
                self.open()?;
                let this = Arc::clone(self);
                blocking(move || {
                    this.profile
                        .change_passphrase(&secret(&current), &secret(&new))
                })
                .await?
                .map_err(|error| store_error(&error))?;
                Reply::Done
            }
            Command::GetSettings => Reply::Settings(lock(&self.open()?.settings).clone()),
            Command::SetSettings(settings) => self.set_settings(settings).await?,
            Command::GetProxy => Reply::Proxy(lock(&self.open()?.route).proxy.clone()),
            Command::SetProxy(proxy) => self.set_proxy(proxy).await?,
            Command::Login {
                instance,
                email,
                password,
            } => {
                let _guard = self.phase_change.lock().await;
                let connector = self.connector_for_login(&instance).await?;
                let credentials = Credentials {
                    email,
                    password: secret(&password),
                };
                let outcome = connector
                    .login(&credentials, SESSION_NAME, &HumanAction::from_click())
                    .await
                    .map_err(|error| api_error(&error))?;
                self.finish_login(connector, outcome).await?
            }
            Command::LoginMfa {
                ticket,
                method,
                code,
            } => self.login_mfa(&ticket, method, &code).await?,
            Command::ImportToken { instance, token } => {
                let _guard = self.phase_change.lock().await;
                let connector = self.connector_for_login(&instance).await?;
                let token = secret(&token);
                let client = connector.resume(token.clone()).await;
                let client = client.map_err(|error| match error.is_invalid_session() {
                    true => ErrorCode::InvalidCredentials.into(),
                    false => api_error(&error),
                })?;
                self.start_account(client, &token, None).await?;
                Reply::Login(LoginOutcome::LoggedIn)
            }
            Command::Logout => {
                let _guard = self.phase_change.lock().await;
                self.logout().await?
            }
            other => return Ok(Err(other)),
        };
        Ok(Ok(reply))
    }

    async fn open_vault(
        self: &Arc<Self>,
        phrase: SecretInput,
        open: fn(&Profile, &SecretString) -> tss_store::Result<Database>,
    ) -> Result<Reply> {
        let _guard = self.phase_change.lock().await;
        if self.is_unlocked() {
            return Err(ErrorCode::Conflict.into());
        }
        let this = Arc::clone(self);
        let database = blocking(move || open(&this.profile, &secret(&phrase)))
            .await?
            .map_err(|error| store_error(&error))?;
        let database = SharedDatabase::new(database);
        let (settings, proxy, account) = with_database(&database, |database| {
            let settings = read_settings(database)?;
            // A damaged value is an error: the vault stays closed, and nothing leaves directly.
            let proxy: Option<Proxy> = read(database, PROXY)?;
            let account: Option<Account> = read(database, ACCOUNT)?;
            Ok((
                settings.unwrap_or_default(),
                proxy.unwrap_or_default(),
                account,
            ))
        })
        .await
        .map_err(|error| outbox_error(&error))?;

        let route = Route::new(proxy, &self.config.client)?;
        let open = Arc::new(Open {
            database,
            settings: Mutex::new(settings),
            route: Mutex::new(route),
            uploads: Mutex::default(),
            account_orders: tokio::sync::Mutex::default(),
            tasks: Mutex::default(),
            activity: Mutex::new(Activity::now()),
            tickets: Mutex::default(),
            online: Mutex::new(None),
            lock_timer: Mutex::new(None),
        });
        *lock(&open.lock_timer) = Some(tokio::spawn(auto_lock(
            Arc::downgrade(self),
            Arc::downgrade(&open),
        )));
        if let Some(account) = account {
            let token = SecretString::from(account.token.as_str());
            self.connect(&open, Start::Stored(account.owner, token), account.session)
                .await;
        }
        *lock(&self.vault) = Some(open);
        self.emit_status();
        Ok(Reply::Done)
    }

    /// Call it with `phase_change` held.
    async fn lock_now(self: &Arc<Self>) -> Result<()> {
        let open = lock(&self.vault).take();
        if let Some(open) = open {
            // Waits for a running transaction, which can take some milliseconds.
            blocking(move || open.close()).await?;
            self.emit_status();
        }
        Ok(())
    }

    /// Locks the vault before the program stops.
    pub async fn shut_down(self: &Arc<Self>) {
        let _guard = self.phase_change.lock().await;
        if self.lock_now().await.is_err() {
            tracing::error!("the vault did not close cleanly");
        }
    }

    async fn set_settings(&self, settings: Settings) -> Result<Reply> {
        if !are_permitted(&settings) {
            return Err(ErrorCode::BadRequest.into());
        }
        let open = self.open()?;
        let mut batch = Batch::new();
        put_settings(&mut batch, &settings).map_err(internal)?;
        open.commit(batch).await?;
        *lock(&open.settings) = settings.clone();
        self.emit(Event::Settings(settings));
        Ok(Reply::Done)
    }

    /// Changes the route of the traffic. Nothing uses the old route when this returns.
    async fn set_proxy(self: &Arc<Self>, proxy: Proxy) -> Result<Reply> {
        let _guard = self.phase_change.lock().await;
        let open = self.open()?;
        if lock(&open.route).proxy == proxy {
            return Ok(Reply::Done);
        }
        let route = Route::new(proxy, &self.config.client)?;
        let mut batch = Batch::new();
        put(&mut batch, PROXY, &route.proxy)?;
        open.commit(batch).await?;
        *lock(&open.route) = route;
        // A sign-in that waits for its code used the old route.
        open.forget_tickets();
        let is_online = lock(&open.online).is_some();
        if is_online {
            // The encryption state has one owner at a time (I8). The lock ends the current one,
            // as it does every day, so no second way to replace it is necessary.
            self.lock_now().await?;
        }
        Ok(Reply::Done)
    }

    async fn connector_for_login(&self, instance: &str) -> Result<Connector> {
        let open = self.open()?;
        if lock(&open.online).is_some() {
            return Err(ErrorCode::Conflict.into());
        }
        let url = ApiUrl::parse(instance).map_err(|error| api_error(&error))?;
        let client = lock(&open.route).client.clone();
        Connector::discover(url, client)
            .await
            .map_err(|error| api_error(&error))
    }

    async fn finish_login(
        self: &Arc<Self>,
        connector: Connector,
        outcome: tss_stoat::LoginOutcome,
    ) -> Result<Reply> {
        let outcome = match outcome {
            tss_stoat::LoginOutcome::Success(client, session) => {
                // Every other call would answer that the session is invalid. The check itself may
                // fail: the connection then finds the problem.
                if client.needs_onboarding().await.unwrap_or(false) {
                    let _ = client.logout(&HumanAction::from_click()).await;
                    return Err(ErrorCode::AccountUnfinished.into());
                }
                self.start_account(client, &session.token, Some(session.id))
                    .await?;
                LoginOutcome::LoggedIn
            }
            tss_stoat::LoginOutcome::Mfa { ticket, methods } => {
                let name = random_name()?;
                let open = self.open()?;
                let mut tickets = lock(&open.tickets);
                if tickets.len() >= MAX_TICKETS {
                    tickets.clear();
                }
                tickets.insert(name.clone(), PendingLogin { connector, ticket });
                LoginOutcome::Mfa {
                    ticket: name,
                    methods: methods.into_iter().filter_map(shown_method).collect(),
                }
            }
            tss_stoat::LoginOutcome::Disabled => return Err(ErrorCode::PermissionDenied.into()),
        };
        Ok(Reply::Login(outcome))
    }

    async fn login_mfa(
        self: &Arc<Self>,
        name: &MfaTicketRef,
        method: MfaMethod,
        code: &SecretInput,
    ) -> Result<Reply> {
        let _guard = self.phase_change.lock().await;
        let open = self.open()?;
        let (connector, ticket) = {
            let tickets = lock(&open.tickets);
            let pending = tickets.get(name).ok_or(ErrorCode::NotFound)?;
            (pending.connector.clone(), pending.ticket.clone())
        };
        let answer = crate::account::answer(method, code);
        // A wrong code keeps the ticket: the user can type another one.
        let outcome = connector
            .login_mfa(&ticket, &answer, SESSION_NAME, &HumanAction::from_click())
            .await
            .map_err(|error| api_error(&error))?;
        lock(&open.tickets).remove(name);
        self.finish_login(connector, outcome).await
    }

    /// Saves a new session, then connects.
    async fn start_account(
        self: &Arc<Self>,
        client: Client,
        token: &SecretString,
        session: Option<Id>,
    ) -> Result<()> {
        let open = self.open()?;
        let owner = Owner {
            instance: client.instance().api.as_str().to_owned(),
            user: client.user_id().clone(),
        };
        // One profile, one account: the history and the keys must not mix.
        if let Some(known) = open.read::<Owner>(OWNER).await?
            && known != owner
        {
            let action = HumanAction::from_click();
            if client.logout(&action).await.is_err() {
                tracing::warn!("a session for another account stays open on the instance");
            }
            return Err(ErrorCode::Conflict.into());
        }
        let mut batch = Batch::new();
        put(&mut batch, OWNER, &owner)?;
        put(
            &mut batch,
            ACCOUNT,
            &Account {
                owner,
                token: Zeroizing::new(token.expose_secret().to_owned()),
                session: session.clone(),
            },
        )?;
        open.commit(batch).await?;
        lock(&open.tickets).clear();
        self.connect(&open, Start::Client(client), session).await;
        self.emit_status();
        Ok(())
    }

    async fn logout(&self) -> Result<Reply> {
        let open = self.open()?;
        match self.client()?.logout(&HumanAction::from_click()).await {
            Ok(()) => {}
            // The session is already gone on the instance.
            Err(error) if error.is_invalid_session() => {}
            // Keep the session, or nobody could revoke it from here.
            Err(error) => return Err(api_error(&error)),
        }
        self.forget_session(&open).await?;
        Ok(Reply::Done)
    }

    async fn forget_session(&self, open: &Open) -> Result<()> {
        let mut batch = Batch::new();
        batch.delete(SPACE, ACCOUNT);
        open.commit(batch).await?;
        open.disconnect();
        self.emit_status();
        Ok(())
    }

    async fn connect(self: &Arc<Self>, open: &Arc<Open>, start: Start, session: Option<Id>) {
        let (user, instance) = match &start {
            Start::Stored(owner, _) => (owner.user.clone(), owner.instance.as_str()),
            Start::Client(client) => (client.user_id().clone(), client.instance().api.as_str()),
        };
        let mut link = Link::new(user);
        link.session = session;
        link.instance = host_of(instance);
        // Before anything else: it says which conversations are encrypted (I3).
        let secure =
            match crate::exchange::open(&open.database, &link.instance, link.state.me()).await {
                Ok(Some((secure, overviews))) => {
                    link.sealed.update(0, overviews);
                    Some(secure)
                }
                Ok(None) => None,
                Err(error) => {
                    link.sealed.broken = true;
                    tracing::error!(%error, "the encrypted conversations cannot be read");
                    None
                }
            };
        match with_database(&open.database, |database| crate::outbox::load_all(database)).await {
            Ok(items) => {
                let items = items.into_iter().map(|item| {
                    let kind = secure.as_ref().filter(|_| !item.is_clear());
                    let kind = kind.and_then(|secure| secure.sealed_kind(&item.nonce).ok()?);
                    (item, kind)
                });
                // Without its line in the history, a sealed item means nothing here.
                let items = items.filter(|(item, kind)| item.is_clear() || kind.is_some());
                link.timeline.restore(items.collect());
            }
            // The account stays usable. The messages stay on the disk.
            Err(error) => tracing::error!(%error, "the outbox cannot be read"),
        }
        let broken = link.sealed.broken;
        let link = Arc::new(Mutex::new(link));
        let task = tokio::spawn(run_connection(
            Arc::downgrade(self),
            Arc::downgrade(open),
            Arc::clone(&link),
            start,
            Config {
                client: lock(&open.route).client.clone(),
                ..self.config.clone()
            },
        ));
        if !broken {
            let live = Live {
                sessions: Arc::clone(self),
                open: Arc::clone(open),
                link: Arc::clone(&link),
            };
            open.spawn(live.start_encryption(secure));
        }
        *lock(&open.online) = Some(Online { link, task });
    }
}

enum Start {
    /// The program started again: the instance has to answer first.
    Stored(Owner, SecretString),
    Client(Client),
}

/// Keeps the connection open and applies the events, until the vault is locked
/// or the session ends. It never writes on Stoat (I9).
async fn run_connection(
    sessions: std::sync::Weak<Sessions>,
    open: std::sync::Weak<Open>,
    link: Arc<Mutex<Link>>,
    start: Start,
    config: Config,
) {
    let set_connection = |connection: Connection| {
        let mut link = lock(&link);
        link.connection = connection;
        // After a lock, nothing may follow the change of phase.
        if let Some(sessions) = sessions.upgrade().filter(|_| !link.closed) {
            sessions.emit(Event::Connection(connection));
        }
    };
    let live = || {
        Some(Live {
            sessions: sessions.upgrade()?,
            open: open.upgrade()?,
            link: Arc::clone(&link),
        })
    };
    let session_ended = || async {
        if let (Some(sessions), Some(open)) = (sessions.upgrade(), open.upgrade()) {
            let ended = Arc::clone(&link);
            // Not in this task: the end of the session aborts it.
            tokio::spawn(async move {
                let _guard = sessions.phase_change.lock().await;
                // The user can have signed in again while we waited.
                let current = lock(&open.online)
                    .as_ref()
                    .is_some_and(|online| Arc::ptr_eq(&online.link, &ended));
                if current && sessions.forget_session(&open).await.is_err() {
                    tracing::warn!("the ended session was not removed");
                }
            });
        }
    };

    let client = match start {
        Start::Client(client) => client,
        Start::Stored(owner, token) => {
            let mut wait = config.gateway.min_backoff;
            loop {
                match resume(&owner, &token, &config.client).await {
                    Ok(client) => break client,
                    Err(error) if error.is_invalid_session() => return session_ended().await,
                    Err(_) => {}
                }
                let retry_in_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
                set_connection(Connection::Offline { retry_in_ms });
                tokio::time::sleep(wait).await;
                set_connection(Connection::Connecting);
                wait = (wait * 2).min(config.gateway.max_backoff);
            }
        }
    };
    let Ok(mut gateway) = client.connect_events(config.gateway.clone()) else {
        tracing::error!("the address of the events is not acceptable");
        return set_connection(Connection::Offline { retry_in_ms: 0 });
    };
    {
        let mut link = lock(&link);
        if link.closed {
            return;
        }
        link.client = Some(client);
        link.commands = Some(gateway.commands());
    }

    while let Some(event) = gateway.next().await {
        match event {
            GatewayEvent::Ready(ready) => {
                let Some(live) = live() else { return };
                live.ready(*ready);
                set_connection(Connection::Online);
                live.resume_lanes();
            }
            GatewayEvent::Event(event) => {
                let Some(live) = live() else { return };
                live.receive(&event);
            }
            GatewayEvent::Disconnected { retry_in } => {
                lock(&link).sealed.disconnected();
                let retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX);
                set_connection(Connection::Offline { retry_in_ms });
            }
            GatewayEvent::Stopped(StopReason::SessionEnded) => return session_ended().await,
            GatewayEvent::Stopped(StopReason::OnboardingNotFinished) => {
                return set_connection(Connection::Offline { retry_in_ms: 0 });
            }
        }
    }
}

async fn resume(
    owner: &Owner,
    token: &SecretString,
    config: &ClientConfig,
) -> tss_stoat::Result<Client> {
    let url = ApiUrl::parse(&owner.instance)?;
    let client = Connector::discover(url, config.clone())
        .await?
        .resume(token.clone())
        .await?;
    if *client.user_id() == owner.user {
        Ok(client)
    } else {
        // A hostile instance cannot put another account in this profile (I6).
        Err(tss_stoat::Error::InvalidResponse("another account"))
    }
}

async fn auto_lock(sessions: std::sync::Weak<Sessions>, open: std::sync::Weak<Open>) {
    loop {
        tokio::time::sleep(LOCK_CHECK).await;
        let (Some(sessions), Some(open)) = (sessions.upgrade(), open.upgrade()) else {
            return;
        };
        if is_idle(&open) {
            // Not in this task: the lock aborts it.
            tokio::spawn(async move {
                let _guard = sessions.phase_change.lock().await;
                // The user can have come back while we waited, or the vault can
                // have been locked and opened again.
                let current = sessions.open().is_ok_and(|now| Arc::ptr_eq(&now, &open));
                if current && is_idle(&open) && sessions.lock_now().await.is_err() {
                    tracing::error!("the automatic lock failed");
                }
            });
        }
    }
}

fn is_idle(open: &Open) -> bool {
    let limit = Duration::from_secs(60 * u64::from(lock(&open.settings).auto_lock_minutes));
    lock(&open.activity).idle() >= limit
}

pub(crate) fn shown_method(method: tss_stoat::model::MfaMethod) -> Option<MfaMethod> {
    use tss_stoat::model::MfaMethod as Stoat;
    match method {
        Stoat::Totp => Some(MfaMethod::Totp),
        Stoat::Recovery => Some(MfaMethod::Recovery),
        Stoat::Password => Some(MfaMethod::Password),
        _ => None,
    }
}

fn random_name() -> Result<MfaTicketRef> {
    MfaTicketRef::new(random_text()?).ok_or_else(|| ErrorCode::Internal.into())
}

/// A name that nobody can guess.
pub(crate) fn random_text() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(internal)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(job).await.map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields of 0.1.0, which refuses any other. Never add one here.
    #[test]
    fn version_0_1_0_can_read_the_saved_settings() {
        let saved = in_first_format(&Settings::default()).unwrap();
        let mut fields: Vec<_> = saved.as_object().unwrap().keys().collect();
        fields.sort_unstable();
        let expected = [
            "auto_lock_minutes",
            "locale",
            "notification_content",
            "notifications",
            "send_read_receipts",
            "theme",
            "typing_in_clear",
            "typing_in_encrypted",
        ];
        assert_eq!(fields, expected);
    }

    #[test]
    fn idle_time_counts_the_sleep_of_the_machine() {
        let mut activity = Activity::now();
        assert!(activity.idle() < Duration::from_secs(5));
        activity.wall = SystemTime::now() - Duration::from_secs(3_600);
        assert!(activity.idle() >= Duration::from_secs(3_600));
        // A clock that went back must not hide the steady time.
        activity.wall = SystemTime::now() + Duration::from_secs(3_600);
        assert!(activity.idle() < Duration::from_secs(5));
    }
}
