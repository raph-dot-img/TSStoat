use tokio::sync::watch;
use tss_mock::Fault;
use tss_stoat::media::Upload;
use tss_stoat::model::FileTag;
use tss_stoat::{Error, FileId, ProfileEdit};

use crate::{click, id, pair, text_message};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03";
const GIF: &[u8] = b"GIF89a\x02\x00\x03\x00";

fn upload(name: &str, bytes: impl Into<bytes::Bytes>) -> Upload {
    Upload {
        name: name.into(),
        bytes: bytes.into(),
    }
}

#[tokio::test]
async fn attachment_goes_up_and_down() {
    let pair = pair().await;
    let content: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
    let (sender, receiver) = watch::channel(0);
    let file = upload("données 1.bin", content.clone());
    let file = pair
        .alice
        .upload_file(&FileTag::Attachments, &file, Some(&sender), &click())
        .await
        .unwrap();
    assert_eq!(*receiver.borrow(), 300_000);

    let mut message = text_message("");
    message.attachments = vec![file.clone()];
    let message = pair
        .alice
        .send_message(&pair.dm, &message, &click())
        .await
        .unwrap();
    let received = pair
        .bob
        .fetch_message(&pair.dm, &message.id)
        .await
        .unwrap()
        .attachments
        .remove(0);
    let media = pair
        .bob
        .media()
        .original(&received, 1_000_000)
        .await
        .unwrap();
    assert_eq!(media.bytes, content);
    // No small version exists, so the server redirects to the original.
    let media = pair
        .bob
        .media()
        .preview(&FileTag::Attachments, &received.id, 1_000_000)
        .await
        .unwrap();
    assert_eq!(media.bytes, content);
    let limited = pair.bob.media().original(&received, 299_999).await;
    assert!(matches!(
        limited,
        Err(Error::ResponseTooLarge { limit: 299_999 })
    ));

    // A file serves for one message only.
    let mut second = text_message("");
    second.attachments = vec![file];
    assert!(
        pair.alice
            .send_message(&pair.dm, &second, &click())
            .await
            .is_err()
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn avatars_are_relayed() {
    let pair = pair().await;
    let media = pair.bob.media();
    for (name, bytes, kind) in [("a.png", PNG, "image/png"), ("a.gif", GIF, "image/gif")] {
        let avatar = pair
            .alice
            .upload_file(&FileTag::Avatars, &upload(name, bytes), None, &click())
            .await
            .unwrap();
        let edit = ProfileEdit {
            avatar: Some(avatar.clone()),
            ..ProfileEdit::default()
        };
        pair.alice.edit_self(&edit, &click()).await.unwrap();
        let shown = pair
            .bob
            .fetch_user(&id(&pair.alice_user.id))
            .await
            .unwrap()
            .avatar
            .unwrap();
        assert_eq!(shown.id, avatar);
        let read = media
            .preview(&FileTag::Avatars, &shown.id, 10_000)
            .await
            .unwrap();
        assert_eq!(
            (read.content_type.as_deref(), &read.bytes[..]),
            (Some(kind), bytes)
        );
    }
    assert!(
        !media
            .default_avatar(&id(&pair.bob_user.id), 10_000)
            .await
            .unwrap()
            .bytes
            .is_empty()
    );
    pair.mock.assert_no_violation();
}

#[tokio::test]
async fn i10_link_images_go_through_the_proxy_of_the_instance() {
    let pair = pair().await;
    let address = "https://tracker.example/pixel.png?a=1&b=é";
    pair.bob.media().proxied(address, 10_000).await.unwrap();
    let records = pair.mock.records();
    assert_eq!(
        records
            .iter()
            .filter(|record| record.operation == "PROXY" && record.path == address)
            .count(),
        1
    );
}

#[tokio::test]
async fn upload_can_be_cancelled() {
    let pair = pair().await;
    let file = upload("large.bin", vec![7u8; 15_000_000]);
    let (sender, mut progress) = watch::channel(0);
    let action = click();
    tokio::select! {
        biased;
        _ = progress.wait_for(|sent| *sent > 0) => {}
        _ = pair.alice.upload_file(&FileTag::Attachments, &file, Some(&sender), &action) => panic!("no cancellation"),
    }
    // The dropped call sends nothing more, so the server never records the file.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(
        pair.mock
            .records()
            .iter()
            .all(|record| record.operation != "UPLOAD /{tag}")
    );
}

#[tokio::test]
async fn upload_limits_are_checked_first() {
    let pair = pair().await;
    let refused = |tag: FileTag, size: usize| {
        let (alice, file) = (pair.alice.clone(), upload("x", vec![0u8; size]));
        async move {
            alice
                .upload_file(&tag, &file, None, &click())
                .await
                .unwrap_err()
        }
    };
    assert!(matches!(
        refused(FileTag::Emojis, 500_001).await,
        Error::FileTooLarge { limit: 500_000, .. }
    ));
    assert!(matches!(
        refused(FileTag::Attachments, 20_000_000).await,
        Error::FileTooLarge { .. }
    ));
    assert!(matches!(
        refused(FileTag::Attachments, 0).await,
        Error::InvalidRequest(_)
    ));
    assert!(
        pair.mock
            .records()
            .iter()
            .all(|record| !record.operation.starts_with("UPLOAD"))
    );

    pair.mock.fail_next("UPLOAD", Fault::Status(500));
    let failed = pair
        .alice
        .upload_file(&FileTag::Attachments, &upload("x", "x"), None, &click())
        .await;
    assert!(matches!(failed, Err(Error::Api { status: 500, .. })));
}

#[tokio::test]
async fn i6_a_download_never_leaves_the_file_server() {
    let pair = pair().await;
    let stranger = tss_mock::MockServer::start(tss_mock::Options::default())
        .await
        .unwrap();
    let address = format!("{}/autumn/avatars/x/name.png", stranger.url());
    pair.mock.fail_next("DOWNLOAD", Fault::Redirect(address));
    let result = pair
        .bob
        .media()
        .preview(&FileTag::Avatars, &FileId::parse("x").unwrap(), 10_000)
        .await;
    assert!(matches!(result, Err(Error::Api { status: 404, .. })));
    assert!(stranger.records().is_empty());
    assert_eq!(
        pair.mock
            .records()
            .iter()
            .filter(|record| record.operation == "DOWNLOAD")
            .count(),
        1
    );
}
