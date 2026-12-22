//! Puts the real program behind the local server.
use futures_util::StreamExt as _;
use tokio_stream::wrappers::BroadcastStream;
use tss_core::program::{ChosenFile, Program};
use tss_core::session::Config;
use tss_ipc::{ApiError, Command, Event, Feature, MediaRef, Reply, UploadReceipt};
use tss_store::Profile;
use tss_web::{Backend, EventStream, MediaBody, Upload};

/// What this version can do. The interface hides the rest.
const FEATURES: &[Feature] = &[
    Feature::DirectEncryption,
    Feature::GroupEncryption,
    Feature::EncryptedFiles,
    Feature::DisappearingMessages,
    Feature::Devices,
    Feature::Backups,
    Feature::Notifications,
    Feature::Reports,
];

pub struct RealBackend(Program);

impl RealBackend {
    pub fn new(profile: Profile, name: &str) -> Self {
        Self::with_default_instance(profile, name, tss_stoat::ApiUrl::OFFICIAL)
    }

    /// The tests must never have the official address in the sign-in form.
    pub fn with_default_instance(profile: Profile, name: &str, instance: &str) -> Self {
        let config = Config {
            profile_name: name.to_owned(),
            default_instance: instance.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            features: FEATURES.to_vec(),
            client: tss_stoat::ClientConfig::default(),
            gateway: tss_stoat::gateway::GatewayConfig::default(),
        };
        Self(Program::new(profile, config))
    }
}

impl Backend for RealBackend {
    async fn dispatch(&self, command: Command) -> Result<Reply, ApiError> {
        self.0.dispatch(command).await
    }

    fn is_unlocked(&self) -> bool {
        self.0.is_unlocked()
    }

    fn events(&self) -> EventStream {
        let Ok((status, events)) = self.0.events() else {
            // The disk does not answer. The page sees a closed stream and tries again.
            return Box::pin(tokio_stream::empty());
        };
        // A page that is too slow missed events: it reads everything again.
        let events = BroadcastStream::new(events).map(|event| event.unwrap_or(Event::Resync));
        Box::pin(tokio_stream::once(Event::Status(status)).chain(events))
    }

    fn upload_limit(&self) -> usize {
        usize::try_from(self.0.upload_limit()).unwrap_or(usize::MAX)
    }

    async fn upload(&self, upload: Upload) -> Result<UploadReceipt, ApiError> {
        let Upload {
            name,
            keep_metadata,
            bytes,
        } = upload;
        self.0
            .upload(ChosenFile {
                name,
                keep_metadata,
                bytes,
            })
            .await
    }

    async fn media(&self, media: MediaRef) -> Result<MediaBody, ApiError> {
        let file = self.0.media(media).await?;
        Ok(MediaBody {
            mime: file.mime.to_owned(),
            bytes: file.bytes,
        })
    }
}
