//! Orders about the devices and the backups of the account. The files that this
//! makes are for the user to save: they never go to Stoat by themselves.

use std::collections::BTreeSet;
use std::sync::Arc;

use bytes::Bytes;
use secrecy::SecretString;
use tss_crypto::wire::DeviceId;
use tss_crypto::{BackupError, BackupTrust, LinkRequest, passphrase};
use tss_ipc::{self as ipc, BackupSignature, Command, ErrorCode, Event, Reply, Settings, UploadId};
use tss_stoat::Id;
use zeroize::Zeroizing;

use crate::exchange::{Refusal, Scope, error};
use crate::live::{Live, Result};
use crate::media::MediaSource;
use crate::sealed::now;
use crate::secure::Secure;
use crate::secure::devices::{
    DeviceError, OwnDevice, Removal, Summary, inspect_backup, inspect_link_package,
};
use crate::views;

impl Refusal for DeviceError {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Secure(failure) => error(failure),
            Self::Backup(BackupError::Weak(_)) => ErrorCode::WeakPassphrase,
            Self::Backup(BackupError::Passphrase(_)) => ErrorCode::WrongPassphrase,
            Self::InUse | Self::Fingerprint => ErrorCode::Conflict,
            Self::AnotherAccount => ErrorCode::PermissionDenied,
            // The user chose this file.
            _ => ErrorCode::UnsupportedFile,
        }
    }
}

fn device_view(device: &OwnDevice) -> ipc::DeviceView {
    ipc::DeviceView {
        id: views::handle(device.id.get().to_string()),
        current: device.current,
        added_at: ipc::TimestampMs::try_from(device.added_ms).unwrap_or(ipc::TimestampMs::MAX),
    }
}

fn device_id(id: &ipc::DeviceId) -> Result<DeviceId> {
    let number: Option<u32> = id.as_str().parse().ok();
    number
        .and_then(|number| DeviceId::try_from(number).ok())
        .ok_or_else(|| ErrorCode::BadRequest.into())
}

fn backup_view(summary: &Summary) -> ipc::BackupSummary {
    ipc::BackupSummary {
        account: format!("{} · {}", summary.account.instance, summary.account.user),
        created_at: ipc::TimestampMs::try_from(summary.created_ms).unwrap_or(ipc::TimestampMs::MAX),
        messages: summary.messages as u64,
        signature: match summary.trust {
            BackupTrust::KnownKey => BackupSignature::Valid,
            BackupTrust::SelfConsistentOnly => BackupSignature::KeyUnknown,
        },
    }
}

impl Live {
    pub async fn devices(&self, command: Command) -> Result<Reply> {
        match command {
            Command::ListDevices => {
                let devices = self.engine(|secure| secure.devices()).await?;
                Ok(Reply::Devices(devices.iter().map(device_view).collect()))
            }
            Command::RevokeDevice { device, stolen } => {
                let device = device_id(&device)?;
                let why = match stolen {
                    true => Removal::Stolen,
                    false => Removal::Retired,
                };
                self.change(Scope::All, move |secure| {
                    secure.revoke_device(device, why, now())
                })
                .await?;
                Ok(Reply::Done)
            }
            Command::BeginDeviceLink => {
                let request = LinkRequest::new();
                let recipient = request.recipient();
                self.lock()?.sealed.link_request = Some(Arc::new(request));
                Ok(Reply::LinkRecipient(recipient))
            }
            Command::CreateLinkPackage { recipient } => {
                let settings = self.settings_to_carry()?;
                let (package, fingerprint) = self
                    .change(Scope::All, move |secure| {
                        secure.create_link_package(recipient.trim(), &settings, now())
                    })
                    .await?;
                let (media, name) = self.offer_file(package, "link")?;
                Ok(Reply::LinkPackage {
                    media,
                    name,
                    fingerprint,
                })
            }
            Command::InspectLinkPackage { package } => {
                let (request, file) = (self.link_request()?, self.chosen(&package)?);
                let summary = self
                    .engine(move |_| inspect_link_package(&request, &file, now()))
                    .await?;
                Ok(Reply::LinkFingerprint(summary.fingerprint))
            }
            Command::FinishDeviceLink {
                package,
                fingerprint,
            } => {
                let (request, file) = (self.link_request()?, self.chosen(&package)?);
                self.adopt(move |secure| {
                    secure.finish_device_link(&request, &file, &fingerprint, now())
                })
                .await?;
                self.open.uploads().remove(&package);
                Ok(Reply::Done)
            }
            Command::ExportBackup { passphrase } => {
                let settings = self.settings_to_carry()?;
                let phrase = SecretString::from(passphrase.expose());
                let file = self
                    .engine(move |secure| {
                        let work = passphrase::calibrate().map_err(BackupError::from)?;
                        secure.export_backup(&phrase, work, &settings, now())
                    })
                    .await?;
                let (media, name) = self.offer_file(file, "backup")?;
                Ok(Reply::File { media, name })
            }
            Command::InspectBackup { file, passphrase } => {
                let phrase = SecretString::from(passphrase.expose());
                let file = self.chosen(&file)?;
                let summary = self
                    .engine(move |secure| inspect_backup(&file, &phrase, Some(secure), now()))
                    .await?;
                Ok(Reply::Backup(backup_view(&summary)))
            }
            Command::ImportBackup {
                file: name,
                passphrase,
                keep_devices,
            } => {
                let phrase = SecretString::from(passphrase.expose());
                let file = self.chosen(&name)?;
                self.adopt(move |secure| secure.import_backup(&file, &phrase, keep_devices, now()))
                    .await?;
                self.open.uploads().remove(&name);
                Ok(Reply::Done)
            }
            _ => Err(ErrorCode::Unsupported.into()),
        }
    }

    fn link_request(&self) -> Result<Arc<LinkRequest>> {
        let request = self.lock()?.sealed.link_request.clone();
        request.ok_or_else(|| ErrorCode::NotFound.into())
    }

    fn chosen(&self, file: &UploadId) -> Result<Bytes> {
        let file = self.open.uploads().get(file).ok_or(ErrorCode::NotFound)?;
        Ok(file.bytes)
    }

    fn settings_to_carry(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(&self.settings()).map_err(|_| ErrorCode::Internal.into())
    }

    /// Keeps an encrypted file until the page downloads it or the vault is locked.
    fn offer_file(&self, bytes: Vec<u8>, kind: &str) -> Result<(ipc::MediaRef, String)> {
        let mut link = self.lock()?;
        // One is enough: the user can make another one.
        link.sealed.made = Some(Bytes::from(bytes));
        link.sealed.made_count += 1;
        let source = MediaSource::Made(link.sealed.made_count);
        let user = link.state.me().clone();
        Ok((
            link.media.handle(source),
            format!("tsstoat-{kind}-{user}.age"),
        ))
    }

    /// Replaces the new keys of this installation, and starts from the history that
    /// came with the others.
    async fn adopt(
        &self,
        job: impl FnOnce(&mut Secure) -> Result<Zeroizing<Vec<u8>>, DeviceError> + Send + 'static,
    ) -> Result<()> {
        // The conversations of the import are not known here before the end of the job.
        // Until then, nothing leaves in clear text (I3).
        let before = std::mem::replace(&mut self.lock()?.sealed.broken, true);
        let installed = self
            .change(Scope::All, |secure| {
                let settings = job(secure)?;
                let channels: BTreeSet<Id> = secure.overviews()?.into_keys().collect();
                Ok::<_, DeviceError>((settings, channels, secure.all_messages()?))
            })
            .await;
        let settings = {
            let mut link = self.lock()?;
            let (settings, channels, messages) = match installed {
                Ok(installed) => installed,
                Err(error) => {
                    link.sealed.broken = before;
                    return Err(error);
                }
            };
            // The new book is not broken: `change` gave it the state.
            link.sealed.renew(&channels);
            link.sealed.load(messages);
            self.emit(&link, [Event::Resync]);
            settings
        };
        if let Ok(settings) = serde_json::from_slice::<Settings>(&settings) {
            // The ones of this version only. If not, the user sets them again.
            let _ = self.sessions.dispatch(Command::SetSettings(settings)).await;
        }
        // The offers that this installation received before are erased.
        self.catch_up();
        Ok(())
    }
}
