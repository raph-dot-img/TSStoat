//! Devices, link packages and backups between real databases (SPEC 7.8 and 7.9).
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use secrecy::SecretString;
use tss_core::conversation::{Privacy, State};
use tss_core::outbox::{Item, SharedDatabase};
use tss_core::secure::devices::{
    DeviceError, Removal, check_data, inspect_backup, inspect_link_package,
};
use tss_core::secure::{Click, ContactTrust, Incoming, Kind, Secure};
use tss_crypto::passphrase::WorkFactor;
use tss_crypto::wire::{Body, SignedArchive, signing};
use tss_crypto::{BackupError, BackupTrust, Draft, Engine, LinkRequest, minisign, open_backup};
use tss_stoat::{HumanAction, Id};
use tss_store::{Profile, Space};
use zeroize::Zeroizing;

const NOW: u64 = 1_798_000_000_000;
const HOST: &str = "stoat.test";
const WORDS: &str = "velours-cactus-orbite-lundi";

fn id(text: &str) -> Id {
    Id::parse(format!("01{text:0>24}")).unwrap()
}

fn alice() -> Id {
    id("A11CE")
}

fn bob() -> Id {
    id("B0B")
}

fn channel() -> Id {
    id("CHANNE1")
}

fn words() -> SecretString {
    SecretString::from(WORDS)
}

fn empty_database() -> (tempfile::TempDir, SharedDatabase) {
    let directory = tempfile::tempdir().unwrap();
    let profile = Profile::open(directory.path(), "a").unwrap();
    let database = profile.create(&words()).unwrap();
    (directory, SharedDatabase::new(database))
}

struct Device {
    secure: Secure,
    database: SharedDatabase,
    user: Id,
    _directory: tempfile::TempDir,
}

impl Device {
    fn new(user: &Id) -> Self {
        let (directory, database) = empty_database();
        let secure = Secure::create(database.clone(), HOST, user, NOW).unwrap();
        Self {
            secure,
            database,
            user: user.clone(),
            _directory: directory,
        }
    }

    /// A new installation, with keys that never served, that imports a file and
    /// starts again.
    fn import(
        user: &Id,
        import: impl FnOnce(&mut Secure) -> Result<Zeroizing<Vec<u8>>, DeviceError>,
    ) -> Self {
        let mut device = Self::new(user);
        let settings = import(&mut device.secure).unwrap();
        assert_eq!(settings[..], b"settings"[..]);
        let before = device.secure.engine().own_identity().unwrap();
        device.secure = Secure::open(device.database.clone(), HOST, user).unwrap();
        assert_eq!(device.secure.engine().own_identity().unwrap(), before);
        device
    }

    fn backup(&self) -> Vec<u8> {
        self.secure
            .export_backup(&words(), WorkFactor::MIN, b"settings", NOW)
            .unwrap()
    }

    fn restore(&self, now: u64) -> Self {
        let file = self.backup();
        Self::import(&self.user, |new| {
            new.import_backup(&file, &words(), false, now)
        })
    }

    fn link(&mut self) -> Self {
        let request = LinkRequest::new();
        let (package, fingerprint) = self
            .secure
            .create_link_package(&request.recipient(), b"settings", NOW)
            .unwrap();
        let summary = inspect_link_package(&request, &package, NOW).unwrap();
        assert_eq!(summary.fingerprint, fingerprint);
        Self::import(&self.user, |new| {
            new.finish_device_link(&request, &package, &fingerprint, NOW)
        })
    }

    fn click<T>(&mut self, now: u64, run: impl FnOnce(&mut Secure, &Click<'_>) -> T) -> T {
        let (channel, action) = (channel(), HumanAction::from_click());
        let kind = Kind::Private { peer: self.peer() };
        let click = Click {
            channel: &channel,
            kind: &kind,
            after: None,
            replaces: None,
            action: &action,
            now,
        };
        run(&mut self.secure, &click)
    }

    fn peer(&self) -> Id {
        if self.user == alice() { bob() } else { alice() }
    }

    fn texts(&self) -> Vec<String> {
        let messages = self.secure.messages(&channel()).unwrap();
        let text = |body: &Body| match body {
            Body::Text(text) => text.clone(),
            other => other.kind().to_owned(),
        };
        messages.iter().map(|m| text(&m.content.body)).collect()
    }

    fn state(&self) -> State {
        let conversation = self.secure.conversation(&channel()).unwrap();
        conversation.unwrap().state
    }

    /// The records of the engine, by the name of their space.
    fn engine_records(&self) -> Vec<(&'static str, Vec<u8>)> {
        let mut records = Vec::new();
        for name in Engine::SPACES {
            for entry in self
                .database
                .run(|db| Ok(db.scan(Space::new(name))?))
                .unwrap()
            {
                records.push((name, entry.unwrap().value.to_vec()));
            }
        }
        records
    }
}

/// A channel of the server.
#[derive(Default)]
struct Channel(usize);

impl Channel {
    fn publish(&mut self, from: &mut Device, item: &Item, now: u64) -> Id {
        self.0 += 1;
        let message = id(&format!("M{}", self.0));
        from.secure.delivered(&item.nonce, &message, now).unwrap();
        message
    }
}

fn show(to: &mut Device, author: &Id, message: &Id, item: &Item, now: u64) -> Incoming {
    let kind = Kind::Private { peer: to.peer() };
    let envelope = item.envelope().unwrap();
    to.secure
        .receive(&channel(), &kind, author, message, envelope, now)
        .unwrap()
}

fn connect(from: &mut Device, to: &mut Device, channel: &mut Channel, now: u64) {
    let peer = to.user.clone();
    let offer = from
        .click(now, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    let message = channel.publish(from, &offer, now);
    let shown = show(to, &from.user, &message, &offer, now);
    assert!(matches!(shown, Incoming::Offer { .. }), "{shown:?}");
    let accepted = to
        .click(now, |secure, click| secure.accept_offer(click, &message))
        .unwrap();
    let message = channel.publish(to, &accepted, now);
    let shown = show(from, &to.user, &message, &accepted, now);
    assert!(matches!(shown, Incoming::Accepted { .. }), "{shown:?}");
}

fn say(from: &mut Device, words: &str, now: u64) -> Item {
    let draft = Draft::new(Body::Text(words.to_owned()));
    from.click(now, |secure, click| {
        secure.send_private(click, Privacy::Encrypted, draft, Vec::new())
    })
    .unwrap()
    .item
}

fn talk(from: &mut Device, to: &mut [&mut Device], words: &str, channel: &mut Channel, now: u64) {
    let item = say(from, words, now);
    let message = channel.publish(from, &item, now);
    for device in to {
        let shown = show(device, &from.user, &message, &item, now);
        assert!(matches!(shown, Incoming::Message { .. }), "{shown:?}");
    }
}

fn pair() -> (Device, Device, Channel) {
    let (mut alice, mut bob) = (Device::new(&alice()), Device::new(&bob()));
    let mut channel = Channel::default();
    connect(&mut alice, &mut bob, &mut channel, NOW);
    talk(&mut alice, &mut [&mut bob], "one", &mut channel, NOW);
    talk(&mut bob, &mut [&mut alice], "two", &mut channel, NOW);
    let number = alice.secure.safety_number(&bob.user).unwrap();
    alice.secure.mark_verified(&bob.user, &number).unwrap();
    (alice, bob, channel)
}

/// The records that a second copy must not have: it would use their keys again.
fn one_time(records: Vec<(&'static str, Vec<u8>)>) -> Vec<(&'static str, Vec<u8>)> {
    let mut records = records;
    records.retain(|(space, _)| !["signal_account", "signal_peer"].contains(space));
    records
}

#[test]
fn i8_a_restored_backup_uses_no_old_key() {
    let (old, mut bob, mut channel) = pair();
    let secrets = one_time(old.engine_records());
    let spaces: BTreeSet<_> = secrets.iter().map(|(space, _)| *space).collect();
    assert!(spaces.contains("signal_session"));

    let file = old.backup();
    let opened = open_backup(&file, &words(), None, NOW).unwrap();
    for (space, secret) in secrets.iter().filter(|(_, secret)| secret.len() >= 32) {
        let found = opened.app_data().windows(secret.len()).any(|w| w == secret);
        assert!(!found, "{space}");
    }

    let now = NOW + 1;
    let mut new = old.restore(now);
    assert!(one_time(new.engine_records()).is_empty());
    let (before, after) = (old.secure.devices().unwrap(), new.secure.devices().unwrap());
    assert_eq!(after.len(), 1);
    assert!(after[0].current);
    assert_ne!(after[0].id, before[0].id);

    // The rest is there, and the conversation does not go back to clear text (I3).
    assert_eq!(new.texts(), ["one", "two"]);
    let trust = new.secure.contact_trust(&bob.user).unwrap();
    assert_eq!(trust, ContactTrust::Verified);
    assert_eq!(new.state(), State::NeedsRekey);
    assert_eq!(
        new.secure.privacy(&self::channel()).unwrap(),
        Privacy::Blocked
    );
    assert_eq!(
        new.secure.periods(&self::channel()).unwrap(),
        old.secure.periods(&self::channel()).unwrap()
    );
    connect(&mut new, &mut bob, &mut channel, now);
    talk(&mut new, &mut [&mut bob], "three", &mut channel, now);
    talk(&mut bob, &mut [&mut new], "four", &mut channel, now);
    assert_eq!(new.texts(), ["one", "two", "three", "four"]);
}

#[test]
fn i5_a_restored_backup_still_sees_a_key_change() {
    let (old, mut bob, mut channel) = pair();
    let now = NOW + 1;
    let mut new = old.restore(now);
    bob.secure.reset_identity(now).unwrap();
    let peer = new.user.clone();
    let offer = bob
        .click(now, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    let message = channel.publish(&mut bob, &offer, now);
    let shown = show(&mut new, &bob.user, &message, &offer, now);
    assert!(matches!(shown, Incoming::KeyChanged { .. }));

    // A new key that waits for a decision still waits after another restoration.
    let mut third = new.restore(now + 1);
    assert_eq!(third.state(), State::KeyChanged);
    let trust = third.secure.contact_trust(&bob.user).unwrap();
    assert_eq!(trust, ContactTrust::KeyChanged);
    let number = third.secure.proposed_safety_number(&bob.user, now + 1);
    let number = number.unwrap().unwrap();
    third
        .secure
        .confirm_key(&bob.user, &number, now + 1)
        .unwrap();
    assert_eq!(third.state(), State::NeedsRekey);
}

#[test]
fn a_message_that_waits_stays_in_its_installation() {
    let (mut old, _, _) = pair();
    say(&mut old, "not sent", NOW);
    assert_eq!(old.texts(), ["one", "two", "not sent"]);
    assert_eq!(old.restore(NOW + 1).texts(), ["one", "two"]);
}

#[test]
fn a_linked_device_has_the_history_and_joins_the_conversation() {
    let (mut phone, mut bob, mut channel) = pair();
    let phone_secrets = one_time(phone.engine_records());
    let mut laptop = phone.link();
    // The laptop has one session, with the phone, and no key of the phone.
    let secrets = one_time(laptop.engine_records());
    assert!(secrets.iter().all(|secret| !phone_secrets.contains(secret)));
    let sessions = secrets.iter().filter(|(s, _)| *s == "signal_session");
    assert_eq!(sessions.count(), 1);
    assert_eq!(laptop.texts(), ["one", "two"]);
    assert_eq!(laptop.state(), State::NeedsRekey);
    for device in [&phone, &laptop] {
        assert_eq!(device.secure.devices().unwrap().len(), 2);
    }

    let peer = bob.user.clone();
    let offer = laptop
        .click(NOW, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    let message = channel.publish(&mut laptop, &offer, NOW);
    let author = phone.user.clone();
    let shown = show(&mut phone, &author, &message, &offer, NOW);
    assert!(matches!(shown, Incoming::OwnDevice));
    show(&mut bob, &author, &message, &offer, NOW);
    let accepted = bob
        .click(NOW, |secure, click| secure.accept_offer(click, &message))
        .unwrap();
    let message = channel.publish(&mut bob, &accepted, NOW);
    show(&mut laptop, &peer, &message, &accepted, NOW);
    let both = &mut [&mut phone, &mut laptop];
    talk(&mut bob, both, "to both", &mut channel, NOW);

    // The phone retires the laptop. Bob learns it with the next message.
    let now = NOW + 1;
    let laptop_id = laptop.secure.devices().unwrap();
    let laptop_id = laptop_id.iter().find(|d| d.current).unwrap().id;
    let own_id = phone.secure.devices().unwrap();
    let own_id = own_id.iter().find(|d| d.current).unwrap().id;
    assert!(
        phone
            .secure
            .revoke_device(own_id, Removal::Retired, now)
            .is_err()
    );
    phone
        .secure
        .revoke_device(laptop_id, Removal::Retired, now)
        .unwrap();
    assert_eq!(phone.state(), State::Encrypted { end: None });
    talk(&mut phone, &mut [&mut bob], "one device", &mut channel, now);
    let item = say(&mut bob, "not for the laptop", now);
    let message = channel.publish(&mut bob, &item, now);
    let shown = show(&mut laptop, &peer, &message, &item, now);
    assert!(matches!(shown, Incoming::NotForThisDevice), "{shown:?}");
}

#[test]
fn i5_a_stolen_device_forces_a_new_identity() {
    let (mut phone, mut bob, mut channel) = pair();
    let mut laptop = phone.link();
    let before = phone.secure.engine().account_fingerprint().unwrap();
    let laptop_id = laptop.secure.devices().unwrap();
    let laptop_id = laptop_id.iter().find(|d| d.current).unwrap().id;
    let now = NOW + 1;
    phone
        .secure
        .revoke_device(laptop_id, Removal::Stolen, now)
        .unwrap();
    assert_ne!(phone.secure.engine().account_fingerprint().unwrap(), before);
    assert_eq!(phone.secure.devices().unwrap().len(), 1);
    assert_eq!(phone.state(), State::NeedsRekey);
    assert!(one_time(phone.engine_records()).is_empty());

    let peer = bob.user.clone();
    let offer = phone
        .click(now, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    let message = channel.publish(&mut phone, &offer, now);
    let author = phone.user.clone();
    let shown = show(&mut bob, &author, &message, &offer, now);
    assert!(matches!(shown, Incoming::KeyChanged { .. }));
    let shown = show(&mut laptop, &author, &message, &offer, now);
    assert!(matches!(shown, Incoming::OwnKeyChanged), "{shown:?}");
}

#[test]
fn i12_a_backup_of_an_unknown_key_is_not_called_authentic() {
    let (old, _, _) = pair();
    let summary = inspect_backup(&old.backup(), &words(), None, NOW).unwrap();
    assert_eq!(summary.trust, BackupTrust::SelfConsistentOnly);
    assert_eq!((summary.messages, summary.created_ms), (2, NOW));
}

#[test]
fn an_import_checks_everything_and_keeps_used_keys() {
    let (mut old, mut bob, _) = pair();
    let file = old.backup();
    let inspect = |known: &Device| inspect_backup(&file, &words(), Some(&known.secure), NOW);
    assert_eq!(inspect(&old).unwrap().trust, BackupTrust::KnownKey);
    assert!(matches!(inspect(&bob), Err(DeviceError::AnotherAccount)));

    let weak = SecretString::from("password");
    assert!(matches!(
        old.secure.export_backup(&weak, WorkFactor::MIN, b"", NOW),
        Err(DeviceError::Backup(BackupError::Weak(_)))
    ));

    let import = |device: &mut Device, words: &str| {
        let words = SecretString::from(words);
        device
            .secure
            .import_backup(&file, &words, false, NOW)
            .map(drop)
    };
    assert!(matches!(
        import(&mut bob, WORDS),
        Err(DeviceError::AnotherAccount)
    ));
    assert!(matches!(import(&mut old, WORDS), Err(DeviceError::InUse)));

    let mut new = Device::new(&alice());
    let first_key = new.secure.engine().account_fingerprint().unwrap();
    // The new keys prove nothing about the account.
    let trust = inspect(&new).unwrap().trust;
    assert_eq!(trust, BackupTrust::SelfConsistentOnly);
    assert!(matches!(
        import(&mut new, "wrong"),
        Err(DeviceError::Backup(_))
    ));
    let request = LinkRequest::new();
    let package = old
        .secure
        .create_link_package(&request.recipient(), b"", NOW);
    let (package, _) = package.unwrap();
    let digits = "0".repeat(30);
    assert!(matches!(
        new.secure
            .finish_device_link(&request, &package, &digits, NOW),
        Err(DeviceError::Fingerprint)
    ));
    // The errors changed nothing.
    assert_eq!(
        new.secure.engine().account_fingerprint().unwrap(),
        first_key
    );
    import(&mut new, WORDS).unwrap();
    assert_eq!(
        new.secure.engine().account_fingerprint().unwrap(),
        old.secure.engine().account_fingerprint().unwrap()
    );
    assert!(matches!(import(&mut new, WORDS), Err(DeviceError::InUse)));
}

#[test]
fn only_a_device_that_published_nothing_is_unused() {
    let unused = |device: &Device| device.secure.is_unused().unwrap();
    let (mut from, mut to) = (Device::new(&alice()), Device::new(&bob()));
    let mut channel = Channel::default();
    assert!(unused(&from) && unused(&to));
    let peer = to.user.clone();
    let offer = from
        .click(NOW, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    assert!(!unused(&from), "the offer can leave at any time");
    let message = channel.publish(&mut from, &offer, NOW);
    // To receive or to decline is not to publish.
    show(&mut to, &from.user, &message, &offer, NOW);
    assert!(unused(&to));
    // An offer still counts after its end.
    from.secure.expire(NOW + 60 * 86_400_000).unwrap();
    assert_eq!(from.state(), State::Plain);
    assert!(!unused(&from));
    to.click(NOW, |secure, click| secure.accept_offer(click, &message))
        .unwrap();
    assert!(!unused(&to));
}

#[test]
fn an_import_leaves_nothing_of_the_first_keys() {
    let (old, mut bob, mut channel) = pair();
    let mut new = Device::new(&alice());
    // Bob writes to the new installation before the import, and Alice has the
    // contact in both places.
    let peer = new.user.clone();
    let offer = bob
        .click(NOW, |secure, click| secure.offer_private(click, &peer))
        .unwrap();
    let message = channel.publish(&mut bob, &offer, NOW);
    show(&mut new, &bob.user, &message, &offer, NOW);
    let first = new.engine_records();
    new.secure
        .import_backup(&old.backup(), &words(), false, NOW + 1)
        .unwrap();
    new.secure = Secure::open(new.database.clone(), HOST, &new.user).unwrap();
    let account = |records: &[(&str, Vec<u8>)]| {
        let mut found = records
            .iter()
            .filter(|(space, _)| *space == "signal_account");
        found.next().unwrap().1.clone()
    };
    let now = new.engine_records();
    assert_ne!(account(&now), account(&first));
    assert!(one_time(now).is_empty());
    let conversation = new.secure.conversation(&self::channel()).unwrap().unwrap();
    assert_eq!(conversation.state, State::NeedsRekey);
    assert_eq!(conversation.offer, None);
    assert_eq!(new.texts(), ["one", "two"]);
    let trust = new.secure.contact_trust(&bob.user).unwrap();
    assert_eq!(trust, ContactTrust::Verified);
    connect(&mut new, &mut bob, &mut channel, NOW + 1);
}

#[test]
fn damaged_data_is_refused() {
    let (old, _, _) = pair();
    let opened = open_backup(&old.backup(), &words(), None, NOW).unwrap();
    let data = opened.app_data();
    assert_eq!(check_data(data).unwrap(), 2);
    assert!(matches!(check_data(&[]), Err(DeviceError::Invalid)));
    assert!(matches!(check_data(&[8, 2]), Err(DeviceError::NewerFormat)));
    assert!(check_data(&data[..data.len() - 1]).is_err());
}

/// An official tool from `TSS_TOOLS`. Without it the test says so and passes, unless
/// `TSS_REQUIRE_TOOLS` is set.
fn tool(name: &str) -> Option<PathBuf> {
    let directory = std::env::var_os("TSS_TOOLS").map(PathBuf::from);
    let found = directory.map(|dir| dir.join(name)).filter(|t| t.is_file());
    if found.is_none() {
        let required = std::env::var_os("TSS_REQUIRE_TOOLS").is_some();
        assert!(!required, "{name} is not in TSS_TOOLS");
        eprintln!("NOT TESTED: {name} is not in TSS_TOOLS");
    }
    found
}

fn run(tool: &Path, args: &[&str], directory: &Path) -> Vec<u8> {
    // `age` looks for its plugins in PATH.
    let output = Command::new(tool)
        .args(args)
        .current_dir(directory)
        .env("PATH", tool.parent().unwrap())
        .env("AGE_PASSPHRASE", WORDS)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

/// The official minisign tool accepts the signature inside an archive.
fn check_signature(minisign_tool: &Path, archive: &[u8], context: &str, directory: &Path) {
    let archive = SignedArchive::decode(archive).unwrap();
    let write = |name, bytes: &[u8]| std::fs::write(directory.join(name), bytes).unwrap();
    write("data", &signing::message(context, &archive.payload));
    write("signature", archive.signature.as_bytes());
    let key = minisign::public_key_text(&archive.minisign_key).unwrap();
    write("key.pub", key.as_bytes());
    let args = ["-V", "-p", "key.pub", "-m", "data", "-x", "signature"];
    run(minisign_tool, &args, directory);
}

#[test]
fn i1_the_official_tools_open_a_backup() {
    let (Some(age), Some(_), Some(minisign_tool)) =
        (tool("age"), tool("age-plugin-batchpass"), tool("minisign"))
    else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let (old, _, _) = pair();
    std::fs::write(directory.path().join("backup.age"), old.backup()).unwrap();
    let args = ["-d", "-j", "batchpass", "backup.age"];
    let archive = run(&age, &args, directory.path());
    check_signature(&minisign_tool, &archive, signing::BACKUP, directory.path());
}

#[test]
fn i1_the_official_tools_open_a_link_package() {
    let (Some(age), Some(keygen), Some(minisign_tool)) =
        (tool("age"), tool("age-keygen"), tool("minisign"))
    else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    run(&keygen, &["-pq", "-o", "key"], path);
    let recipient = String::from_utf8(run(&keygen, &["-y", "key"], path)).unwrap();
    let mut old = Device::new(&alice());
    let package = old.secure.create_link_package(&recipient, b"", NOW);
    std::fs::write(path.join("link.age"), package.unwrap().0).unwrap();
    let archive = run(&age, &["-d", "-i", "key", "link.age"], path);
    check_signature(&minisign_tool, &archive, signing::DEVICE_LINK, path);
}
